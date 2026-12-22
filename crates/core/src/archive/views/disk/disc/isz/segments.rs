//! Unencrypted ISZ v1 sets. The segment table names the chunk beginning
//! at each part and how much of its final chunk continues in the next.
//! The table and the chunk pointers must agree on every boundary.
use super::super::{
    ISZ, ImageOrigin, JoinedSource, Mapping, OpenedArchive, Parts, ProviderSource, ReadSource,
    SidecarAccess, SidecarKind, SidecarReference, part_bytes,
};
use super::{Header, Index, SIGNATURE, Span, bad, le32, le64};
use crate::archive::{ArchiveError, ArchiveLimits, CancellationToken, OpenProgressSink};
use std::collections::HashSet;
use std::ffi::OsString;
use std::path::Path;
use std::sync::Arc;

const RECORD: u64 = 24;
const MAX_SEGMENTS: u64 = 99;

pub(super) struct Part {
    len: u64,
    pub(super) past_chunk: u64,
    /// Logical end of that chunk including bytes in the following file.
    pub(super) end: u64,
    pub(super) carry: u64,
}

fn table(first: &[u8], header: &Header, raw: &[u8]) -> Result<Vec<Part>, ArchiveError> {
    let invalid = || bad("invalid ISZ segment table");
    let maximum = le64(first, 17);
    let mut parts = Vec::new();
    let mut logical = 0u64;
    let mut next = 0u64;
    let mut offset = header.data;
    let mut skip = 0;
    for row in raw.as_chunks::<24>().0 {
        let mut b = *row;
        for (i, c) in b.iter_mut().enumerate() {
            *c ^= !SIGNATURE[i % 4];
        }
        let len = le64(&b, 0);
        if len == 0 {
            if parts.len() < 2 || next != header.count || offset != header.header_size {
                return Err(invalid());
            }
            return Ok(parts);
        }
        let count = le32(&b, 8);
        let chunk = le32(&b, 12);
        let start = le32(&b, 16);
        let carry = le32(&b, 20);
        if len > maximum
            || start != offset
            || len < start
            || chunk != next
            // The final segment can contain just the end of the last chunk.
            || (count == 0 && !(next == header.count && start > header.header_size && len == start && carry == 0))
            || count > header.count - next
        {
            return Err(invalid());
        }
        logical = logical.checked_add(len - skip).ok_or_else(invalid)?;
        next += count;
        parts.push(Part {
            len,
            past_chunk: next,
            end: logical.checked_add(carry).ok_or_else(invalid)?,
            carry,
        });
        skip = header.header_size;
        offset = skip + carry;
    }
    Err(invalid())
}

fn name(path: &Path, index: usize) -> Result<OsString, ArchiveError> {
    let invalid = || bad("missing ISZ segment name");
    let stem = path.file_stem().ok_or_else(invalid)?;
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .filter(|s| s.eq_ignore_ascii_case("isz"))
        .ok_or_else(invalid)?;
    if let Some(text) = stem.to_str()
        && let Some((base, suffix)) = text.rsplit_once('.')
        && let Some((prefix, number)) = suffix.split_at_checked(4)
        && prefix.eq_ignore_ascii_case("part")
        && matches!(number, "01" | "001")
    {
        return Ok(format!(
            "{base}.{prefix}{:0width$}.{ext}",
            index + 1,
            width = number.len()
        )
        .into());
    }
    let letter = if ext.starts_with('I') { 'I' } else { 'i' };
    let mut next = stem.to_owned();
    next.push(format!(".{letter}{index:02}"));
    Ok(next)
}

/// Resolve the table in the first file before touching any neighbors.
/// The index reads the same bytes again for the revision check.
pub(in super::super) fn open_set(
    source: ProviderSource,
    first: &[u8],
    access: &SidecarAccess,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    progress: &OpenProgressSink,
) -> Result<OpenedArchive, ArchiveError> {
    let ProviderSource { path, file, meter } = source;
    let origin = Arc::new(ImageOrigin {
        path: path.clone(),
        file: file.try_clone()?,
    });
    let parts = Parts::new(Arc::clone(&access.resolver), Arc::default(), &access.budget);
    let selected = parts.push_selected(&path, file)?;
    let header = super::header(first)?;
    let at = le32(first, 39);
    let end = if header.table > at {
        header.table
    } else {
        header.data
    };
    if at < header.header_size
        || at >= end
        || le64(first, 17) == 0
        || header.data > selected.len()
        || (header.table != 0
            && header.table < at
            && header.table + header.count * header.width > at)
    {
        return Err(bad("invalid ISZ segment table"));
    }
    let len = (end - at).min(RECORD * (MAX_SEGMENTS + 1));
    if len + 48 > limits.max_metadata_bytes
        || len > limits.max_read_bytes.saturating_sub(meter.total())
    {
        return Err(ArchiveError::LimitExceeded("ISZ segment table".into()));
    }
    let raw = part_bytes(&selected, at, len, cancel)?;
    meter.add(len);
    let entries = table(first, &header, &raw)?;
    if entries[0].len != selected.len() {
        return Err(bad("incorrect first ISZ segment size"));
    }
    let mut seen = HashSet::from([selected.key()]);
    for (index, entry) in entries.iter().enumerate().skip(1) {
        cancel.check()?;
        access.budget.check()?;
        let file = parts.resolve(
            SidecarKind::Extent,
            SidecarReference::Derived(name(&path, index)?),
            &[access.selected],
            &access.budget,
        )?;
        if file.len() != entry.len || !seen.insert(file.key()) {
            return Err(bad("incorrect or repeated ISZ segment"));
        }
    }

    let joined = Arc::new(JoinedSource::new(parts)?);
    let physical = Span::whole(joined.len());
    let mut ix = Index::from_source(joined, path, meter, limits, cancel, progress);
    let h = ix.read(physical.part(0, header.header_size)?)?;
    if &h[..48] != first || ix.read(physical.part(at, len)?)? != raw {
        return Err(ArchiveError::SourceChanged);
    }
    let mut map = Mapping::new();
    let mut start = 0;
    for (i, entry) in entries.iter().enumerate() {
        let span = physical.part(start, entry.len)?;
        if i == 0 {
            map.data(&mut ix, span)?;
        } else {
            let other = ix.read(span.part(0, header.header_size)?)?;
            // Signature, version, serial, geometry, storage flags, chunk
            // count and pointer width identify this volume set.
            if other[..34] != h[..34] || usize::from(other[34]) != i {
                return Err(bad("ISZ segment header does not match the first file"));
            }
            map.data(
                &mut ix,
                span.part(header.header_size, entry.len - header.header_size)?,
            )?;
        }
        start = span.end();
    }
    let whole = ix.use_disk_mapping(map, Arc::clone(&origin));
    ix.fact("Segments", entries.len().to_string());
    super::read_chunks(&mut ix, whole, header, &entries)?;
    ix.finish_from(origin, ISZ)
}
