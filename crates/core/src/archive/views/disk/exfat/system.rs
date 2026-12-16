use super::{ArchiveError, Directory, Index, Links, Span, bad, le32, le64, metadata};

pub(super) struct Tables {
    links: Links,
    bitmap: Vec<u8>,
    heap: Span,
    pub unit: u64,
    pub uppercase: Vec<u16>,
}

impl Tables {
    pub fn load(
        ix: &mut Index<'_>,
        root: &Directory,
        heap: Span,
        unit: u64,
        mut links: Links,
    ) -> Result<Self, ArchiveError> {
        let map = system_entry(ix, &root.data, 0x81)?;
        let case = system_entry(ix, &root.data, 0x82)?;
        if map[1] != 0 || le64(map, 24) != (heap.len / unit).div_ceil(8) {
            return Err(bad("invalid exFAT allocation bitmap"));
        }
        let size = le64(case, 24);
        if size == 0 || size > 131072 || !size.is_multiple_of(2) {
            return Err(bad("invalid exFAT up-case table length"));
        }
        let areas = links.chain(ix, le32(map, 20), Some(le64(map, 24)))?;
        let mapping = links.chain(ix, le32(case, 20), Some(size))?;
        ix.retain(le64(map, 24))?;
        let bitmap = metadata(ix, &areas)?;
        let uppercase = ix.with_scratch(size, |ix| {
            let data = metadata(ix, &mapping)?;
            decode_case(ix, &data, le32(case, 4))
        })?;
        let tables = Self {
            links,
            bitmap,
            heap,
            unit,
            uppercase,
        };
        for spans in [&root.areas, &areas, &mapping] {
            tables.allocated(ix, spans)?;
        }
        Ok(tables)
    }
    pub fn stream(
        &mut self,
        ix: &mut Index<'_>,
        first: u64,
        size: u64,
        contiguous: bool,
    ) -> Result<Vec<Span>, ArchiveError> {
        let areas = if contiguous {
            if size == 0 {
                return Err(bad("empty exFAT stream with a contiguous run"));
            }
            self.links.contiguous(ix, first, size)?
        } else {
            self.links.chain(ix, first, Some(size))?
        };
        self.allocated(ix, &areas)?;
        Ok(areas)
    }
    fn allocated(&self, ix: &Index<'_>, areas: &[Span]) -> Result<(), ArchiveError> {
        for span in areas {
            let first = (span.at - self.heap.at) / self.unit;
            let end = first + span.len.div_ceil(self.unit);
            for cluster in first..end {
                if cluster.is_multiple_of(4096) {
                    ix.check()?;
                }
                if self.bitmap[(cluster / 8) as usize] & (1 << (cluster % 8)) == 0 {
                    return Err(bad("unallocated exFAT cluster in a stream"));
                }
            }
        }
        Ok(())
    }
}

fn system_entry<'a>(
    ix: &Index<'_>,
    data: &'a [u8],
    kind: u8,
) -> Result<&'a [u8; 32], ArchiveError> {
    let mut entry = None;
    for block in data.as_chunks::<32>().0.iter().take_while(|b| b[0] != 0) {
        ix.check()?;
        if block[0] == kind && entry.replace(block).is_some() {
            return Err(bad("duplicate exFAT system file"));
        }
    }
    entry.ok_or_else(|| bad("missing exFAT system file"))
}

/// The on-disk mapping can compress a consecutive range of identity
/// mappings. The final U+FFFF maps to itself, with no count following.
fn decode_case(ix: &mut Index<'_>, data: &[u8], checksum: u64) -> Result<Vec<u16>, ArchiveError> {
    let sum = data
        .iter()
        .fold(0u32, |n, &b| n.rotate_right(1).wrapping_add(u32::from(b)));
    if u64::from(sum) != checksum {
        return Err(bad("exFAT up-case checksum mismatch"));
    }
    ix.retain(131072)?;
    let mut table = Vec::with_capacity(65536);
    let mut words = data
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(u16::from_le_bytes);
    let invalid = || bad("invalid exFAT up-case mapping");
    while let Some(word) = words.next() {
        if table.len() >= 65536 {
            return Err(invalid());
        }
        if word == 0xffff && table.len() != 65535 {
            let count = usize::from(words.next().ok_or_else(invalid)?);
            if count == 0 || count > 65536 - table.len() {
                return Err(invalid());
            }
            table.extend((table.len()..table.len() + count).map(|i| i as u16));
        } else {
            table.push(word)
        }
    }
    if table.len() != 65536 {
        return Err(invalid());
    }
    Ok(table)
}
