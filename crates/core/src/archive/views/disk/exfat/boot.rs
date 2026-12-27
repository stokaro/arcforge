//! The first 12 sectors of a volume describe it and end with a checksum. The
//! next 12 are a copy of them.
use super::{ArchiveError, Index, Span, bad};

/// How many sectors of a region the checksum covers.
const COVERED: usize = 11;

/// The boot region to read the volume with. `head` is the first sector.
pub(super) fn region(
    ix: &mut Index<'_>,
    image: Span,
    head: &[u8],
) -> Result<Vec<u8>, ArchiveError> {
    if !(9..=12).contains(&head[108]) || head[109] > 25 - head[108] {
        return Err(bad("invalid exFAT cluster or sector size"));
    }
    let len = 12 << head[108];
    let Ok(copy) = image.part(len, len) else {
        return Err(bad("the image ends before the list of its files"));
    };
    let first = ix.read(image.part(0, len)?)?;
    // The sizes were checked in `head`, which is another read of the same bytes.
    if first[108..110] != head[108..110] {
        return Err(bad("the start of the volume changed while it was read"));
    }
    let second = ix.read(copy)?;
    let same_layout =
        second.starts_with(b"\xeb\x76\x90EXFAT   ") && second[108..110] == head[108..110];
    let (use_first, use_second) = (is_whole(&first), same_layout && is_whole(&second));
    if !use_first {
        ix.damaged(if use_second {
            "The boot region of the volume is damaged. ArcForge reads its copy.".into()
        } else {
            "The boot region of the volume and its copy do not match their checksums.".into()
        });
    } else if !use_second || !is_same(&first, &second) {
        ix.warnings.push(
            "The copy of the boot region is not the same. ArcForge reads the first one.".into(),
        );
    }
    Ok(if !use_first && use_second {
        second
    } else {
        first
    })
}

/// These bytes change while the volume is used, and the copy keeps the old
/// ones.
fn changes(at: usize) -> bool {
    matches!(at, 106 | 107 | 112)
}

fn is_whole(region: &[u8]) -> bool {
    let (data, checks) = region.split_at(region.len() / 12 * COVERED);
    let sum = data
        .iter()
        .enumerate()
        .filter(|(at, _)| !changes(*at))
        .fold(0u32, |sum, (_, &byte)| {
            sum.rotate_right(1).wrapping_add(byte.into())
        });
    let mut checks = checks.as_chunks::<4>().0.iter();
    checks.all(|check| *check == sum.to_le_bytes())
}

fn is_same(first: &[u8], second: &[u8]) -> bool {
    let mut pairs = first.iter().zip(second).enumerate();
    pairs.all(|(at, (a, b))| changes(at) || a == b)
}
