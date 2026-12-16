//! SquashFS metadata references combine a physical block position and an
//! offset in its decompressed bytes. Preserve both when joining the tables.
use super::super::packed;
use super::{ArchiveError, Index, Span, bad, le16, wide};
use std::collections::BTreeMap;

const PAGE: u64 = 8192;

#[derive(Default)]
pub(super) struct Table {
    pub data: Vec<u8>,
    blocks: BTreeMap<u64, usize>,
}

impl Table {
    pub fn location(&self, reference: u64) -> Result<usize, ArchiveError> {
        let offset = reference & 0xffff;
        let pos = self
            .blocks
            .get(&(reference >> 16))
            .ok_or_else(|| bad("unknown SquashFS metadata block"))?;
        let i = *pos + offset as usize;
        if offset >= PAGE || i >= self.data.len() {
            return Err(bad("invalid SquashFS metadata offset"));
        }
        Ok(i)
    }

    pub fn read(ix: &mut Index<'_>, area: Span) -> Result<Self, ArchiveError> {
        let mut table = Self::default();
        let mut at = area.at;
        while at < area.end() {
            let relative = at - area.at;
            let (page, end) = block(ix, area, at)?;
            if end < area.end() && page.len() != PAGE as usize {
                return Err(bad("short SquashFS metadata block"));
            }
            ix.retain(128 + page.len() as u64)?;
            table
                .data
                .try_reserve_exact(page.len())
                .map_err(|_| bad("SquashFS metadata size"))?;
            table.blocks.insert(relative, table.data.len());
            table.data.extend_from_slice(&page);
            at = end;
        }
        Ok(table)
    }
}

/// Read the lookup table ending at this boundary, then move the boundary
/// back to the first block it describes. Index pages must be contiguous.
pub(super) fn indexed(
    ix: &mut Index<'_>,
    end: &mut u64,
    index: u64,
    bytes: u64,
) -> Result<Vec<u8>, ArchiveError> {
    if bytes == 0 {
        if index != *end && index != u64::MAX {
            return Err(bad("incorrect empty SquashFS table"));
        }
        return Ok(Vec::new());
    }
    let count = bytes.div_ceil(PAGE);
    if index < 96 || index.checked_add(count * 8) != Some(*end) {
        return Err(bad("invalid SquashFS lookup index"));
    }
    let pointers = ix.read(Span {
        at: index,
        len: count * 8,
    })?;
    let first = wide(&pointers, 0);
    if first < 96 || first >= index || count > (index - first) / 3 {
        return Err(bad("invalid SquashFS lookup block start"));
    }
    ix.retain(bytes + count * 8)?;
    let mut result = Vec::new();
    result
        .try_reserve_exact(bytes as usize)
        .map_err(|_| bad("SquashFS lookup table size"))?;
    let mut at = first;
    for pointer in pointers.as_chunks::<8>().0 {
        if wide(pointer, 0) != at {
            return Err(bad("noncontiguous SquashFS lookup blocks"));
        }
        let (page, next) = block(ix, Span::whole(index), at)?;
        if page.len() as u64 != (bytes - result.len() as u64).min(PAGE) {
            return Err(bad("wrong SquashFS lookup block length"));
        }
        result.extend_from_slice(&page);
        at = next;
    }
    if at != index {
        return Err(bad("invalid SquashFS lookup length"));
    }
    *end = first;
    Ok(result)
}

fn block(ix: &mut Index<'_>, area: Span, at: u64) -> Result<(Vec<u8>, u64), ArchiveError> {
    let header = ix.read(area.part(at - area.at, 2)?)?;
    let size = le16(&header, 0);
    let len = size & 0x7fff;
    if len == 0 || len > PAGE {
        return Err(bad("invalid SquashFS metadata length"));
    }
    let span = area.part(at - area.at + 2, len)?;
    let stored = size & 0x8000 != 0;
    let scratch = if stored {
        PAGE
    } else {
        len + PAGE + packed::WORKSPACE
    };
    ix.with_scratch(scratch, |ix| {
        let bytes = ix.read(span)?;
        if stored {
            return Ok((bytes, span.end()));
        }
        let max = PAGE.min(ix.remaining_decode());
        if max == 0 {
            return Err(ArchiveError::LimitExceeded(
                "SquashFS metadata output".into(),
            ));
        }
        let mut page = Vec::with_capacity(max as usize);
        let result = packed::inflate(
            &bytes,
            &mut page,
            PAGE,
            max,
            ix.cancellation(),
            ix.deadline(),
        );
        ix.decoded_metadata(page.len() as u64)?;
        result?;
        if page.is_empty() {
            return Err(bad("empty SquashFS metadata block"));
        }
        Ok((page, span.end()))
    })
}
