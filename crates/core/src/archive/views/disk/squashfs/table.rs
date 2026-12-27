//! SquashFS metadata references combine a physical block position and an
//! offset in its decompressed bytes. Preserve both when joining the tables.
use super::super::decoder::Decoder;
use super::{ABSENT, ArchiveError, Codec, HEADER, Index, Span, bad, le16, le64};
use std::collections::BTreeMap;

pub(super) const PAGE: u64 = 8192;

/// Metadata blocks that follow each other.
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
}

/// A table whose blocks a list of pointers names.
pub(super) struct Lookup {
    pub data: Vec<u8>,
    /// Where its first block is, or [`ABSENT`].
    pub first: u64,
}

impl Lookup {
    pub fn empty() -> Self {
        Self {
            data: Vec::new(),
            first: ABSENT,
        }
    }
}

/// Reads metadata blocks with the one compressor of the image.
pub(super) struct Blocks {
    codec: Codec,
    decoder: Decoder,
}

impl Blocks {
    pub fn new(codec: Codec) -> Self {
        Self {
            codec,
            decoder: Decoder::default(),
        }
    }

    pub fn table(&mut self, ix: &mut Index<'_>, area: Span) -> Result<Table, ArchiveError> {
        let mut table = Table::default();
        let mut at = area.at;
        while at < area.end() {
            let relative = at - area.at;
            let (page, end) = self.block(ix, area, at)?;
            if end < area.end() && page.len() != PAGE as usize {
                return Err(bad("short SquashFS metadata block"));
            }
            ix.retain(128 + page.len() as u64)?;
            table
                .data
                .try_reserve(page.len())
                .map_err(|_| bad("SquashFS metadata size"))?;
            table.blocks.insert(relative, table.data.len());
            table.data.extend_from_slice(&page);
            at = end;
        }
        Ok(table)
    }

    /// The `bytes` of a table whose list of blocks starts at `index`.
    pub fn lookup(
        &mut self,
        ix: &mut Index<'_>,
        used: Span,
        index: u64,
        bytes: u64,
    ) -> Result<Lookup, ArchiveError> {
        if bytes == 0 {
            return Ok(Lookup::empty());
        }
        let count = bytes.div_ceil(PAGE);
        let list = used
            .table(index, count, 8)
            .map_err(|_| bad("invalid SquashFS lookup index"))?;
        if count > index / 3 {
            return Err(bad("invalid SquashFS lookup index"));
        }
        let pointers = ix.read(list)?;
        ix.retain(bytes)?;
        let mut data = Vec::new();
        data.try_reserve_exact(bytes as usize)
            .map_err(|_| bad("SquashFS lookup table size"))?;
        for pointer in pointers.as_chunks::<8>().0 {
            let at = le64(pointer, 0);
            if at < HEADER || at >= index {
                return Err(bad("invalid SquashFS lookup block start"));
            }
            let (page, _) = self.block(ix, Span::whole(index), at)?;
            if page.len() as u64 != (bytes - data.len() as u64).min(PAGE) {
                return Err(bad("wrong SquashFS lookup block length"));
            }
            data.extend_from_slice(&page);
        }
        Ok(Lookup {
            data,
            first: le64(&pointers, 0),
        })
    }

    fn block(
        &mut self,
        ix: &mut Index<'_>,
        area: Span,
        at: u64,
    ) -> Result<(Vec<u8>, u64), ArchiveError> {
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
            len + PAGE + self.codec.workspace(PAGE)
        };
        ix.with_scratch(scratch, |ix| {
            let bytes = ix.read(span)?;
            if stored {
                return Ok((bytes, span.end()));
            }
            if ix.remaining_decode() == 0 {
                return Err(ArchiveError::LimitExceeded(
                    "SquashFS metadata output".into(),
                ));
            }
            let mut page = Vec::new();
            let used = self
                .decoder
                .decode(self.codec, &bytes, &mut page, PAGE as usize)?;
            ix.decoded_metadata(page.len() as u64)?;
            if page.is_empty() || used != bytes.len() {
                return Err(bad("invalid SquashFS metadata block"));
            }
            Ok((page, span.end()))
        })
    }
}
