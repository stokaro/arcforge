//! What the compressor was told, for Info. The blocks decode without it.
use super::{ArchiveError, Codec, HEADER, Index, Span, le16, le32};

/// The names of the bits that are set in `value`.
fn names(value: u64, names: &[&str]) -> String {
    let set = names
        .iter()
        .enumerate()
        .filter(|(bit, _)| value >> bit & 1 == 1);
    set.map(|(_, name)| *name).collect::<Vec<_>>().join(", ")
}

pub(super) fn read(ix: &mut Index<'_>, used: Span, codec: Codec) -> Result<(), ArchiveError> {
    let text = match block(ix, used)? {
        Some(b) => describe(&b, codec),
        None => None,
    };
    match text {
        Some(text) => ix.fact("Compressor options", text),
        None => ix.warnings.push(
            "The compressor options of the SquashFS image are not in a known form. ArcForge does not need them.".into(),
        ),
    }
    Ok(())
}

/// A stored metadata block of a few numbers follows the superblock.
fn block(ix: &mut Index<'_>, used: Span) -> Result<Option<Vec<u8>>, ArchiveError> {
    let Ok(head) = used.part(HEADER, 2) else {
        return Ok(None);
    };
    let size = le16(&ix.read(head)?, 0);
    let len = size & 0x7fff;
    match used.part(HEADER + 2, len) {
        Ok(area) if size & 0x8000 != 0 && len <= 64 => Ok(Some(ix.read(area)?)),
        _ => Ok(None),
    }
}

fn describe(b: &[u8], codec: Codec) -> Option<String> {
    let first = (b.len() >= 4).then(|| le32(b, 0))?;
    let second = (b.len() >= 8).then(|| le32(b, 4));
    Some(match codec {
        Codec::Zlib => {
            let (window, strategies) = (second? & 0xffff, second? >> 16);
            let used = names(
                strategies,
                &[
                    "default",
                    "filtered",
                    "huffman_only",
                    "run_length_encoded",
                    "fixed",
                ],
            );
            let used = if used.is_empty() {
                "default".into()
            } else {
                used
            };
            format!("level {first}, window size {window}, strategy {used}")
        }
        Codec::Xz => {
            let filters = names(
                second?,
                &[
                    "x86", "powerpc", "ia64", "arm", "armthumb", "sparc", "arm64", "riscv",
                ],
            );
            let filters = if filters.is_empty() {
                "none".into()
            } else {
                filters
            };
            format!("dictionary size {first}, filters {filters}")
        }
        Codec::Lzo => {
            let algorithm = [
                "lzo1x_1",
                "lzo1x_1_11",
                "lzo1x_1_12",
                "lzo1x_1_15",
                "lzo1x_999",
            ]
            .get(usize::try_from(first).ok()?)?;
            format!("{algorithm}, level {}", second?)
        }
        Codec::Lz4 if second? & 1 == 1 => "high compression".into(),
        Codec::Lz4 => "default".into(),
        Codec::Zstd => format!("level {first}"),
        _ => return None,
    })
}
