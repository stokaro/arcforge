//! Whether an archive goes on after the bytes that are there, by what its
//! first bytes say. The parts of a set do when the last of them is missing.

use super::ReadSource;
use crate::archive::ArchiveError;

const SEVEN_ZIP: &[u8] = b"7z\xbc\xaf\x27\x1c";
const CABINET: &[u8] = b"MSCF\0\0\0\0";
const IMAGE: &[u8] = b"MSWIM\0\0\0";
const ZIP_ENTRY: &[u8] = b"PK\x03\x04";
const ZIP_END: &[u8] = b"PK\x05\x06";

/// The end record of a ZIP and the longest comment after it.
const ZIP_TAIL: u64 = 22 + 65_535;

/// The header of a WIM, the longest one read here.
const HEAD: usize = 148;

/// Whether `source` starts with a 7z, CAB, WIM or ZIP that goes on after its
/// end. Other formats say no such thing at their start.
pub(super) fn goes_on(source: &dyn ReadSource) -> Result<bool, ArchiveError> {
    let mut head = [0; HEAD];
    let count = read_full(source, 0, &mut head)?;
    let head = &head[..count];
    let length = source.len();
    if head.starts_with(ZIP_ENTRY) {
        return Ok(!has_zip_end(source)?);
    }
    Ok(declared_length(head).is_some_and(|declared| declared > length))
}

/// The length of the archive by its header. `None` where that is not whole
/// or does not say.
fn declared_length(head: &[u8]) -> Option<u64> {
    if head.starts_with(SEVEN_ZIP) {
        // The end header comes last, counted from the end of this one.
        let end = number(head, 12, 8)?.checked_add(number(head, 20, 8)?)?;
        return (end != 0).then(|| end.saturating_add(32));
    }
    if head.starts_with(CABINET) {
        return number(head, 8, 4);
    }
    if head.starts_with(IMAGE) {
        // The offset table, the XML data, the boot metadata and the integrity
        // table: 7 bytes of size, one of flags, and the offset.
        return [48, 72, 96, 124]
            .into_iter()
            .map(|at| Some(number(head, at, 7)?.saturating_add(number(head, at + 8, 8)?)))
            .collect::<Option<Vec<_>>>()?
            .into_iter()
            .max();
    }
    None
}

fn number(head: &[u8], at: usize, size: usize) -> Option<u64> {
    let mut bytes = [0; 8];
    bytes[..size].copy_from_slice(head.get(at..at + size)?);
    Some(u64::from_le_bytes(bytes))
}

fn has_zip_end(source: &dyn ReadSource) -> Result<bool, ArchiveError> {
    let start = source.len().saturating_sub(ZIP_TAIL);
    let mut tail = vec![0; usize::try_from(source.len() - start).unwrap_or(0)];
    let count = read_full(source, start, &mut tail)?;
    Ok(tail[..count]
        .windows(ZIP_END.len())
        .any(|bytes| bytes == ZIP_END))
}

fn read_full(
    source: &dyn ReadSource,
    offset: u64,
    buffer: &mut [u8],
) -> Result<usize, ArchiveError> {
    let mut filled = 0;
    while filled < buffer.len() {
        match source.read_at(offset + filled as u64, &mut buffer[filled..])? {
            0 => break,
            count => filled += count,
        }
    }
    Ok(filled)
}

#[cfg(test)]
mod tests {
    use super::declared_length;

    #[test]
    fn a_header_that_is_cut_or_says_nothing_has_no_length() {
        assert_eq!(declared_length(b"7z\xbc\xaf\x27\x1c\0\x04"), None);
        // What an interrupted writer leaves.
        let mut started = b"7z\xbc\xaf\x27\x1c\0\x04".to_vec();
        started.resize(32, 0);
        assert_eq!(declared_length(&started), None);
        assert_eq!(declared_length(b"MSCF\0\0\0\0"), None);
        assert_eq!(declared_length(&[0; 148]), None);
        let mut far = started;
        far[12..28].fill(0xff);
        assert_eq!(declared_length(&far), None);
    }
}
