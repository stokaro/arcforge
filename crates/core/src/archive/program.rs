//! Where the program in a file ends and what was put after it starts. The
//! headers say it: nothing is searched for, and nothing is run.

use super::ArchiveError;
use super::provider::BudgetReader;

#[cfg(not(arcforge_variant = "unpacker-free"))]
mod objects;
#[cfg(not(arcforge_variant = "unpacker-free"))]
pub(super) use objects::end_of_object;

/// The bytes after a program.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Span {
    pub start: u64,
    pub end: u64,
    /// A signature follows, which starts at a multiple of 8.
    pub signed: bool,
    /// The parts of a 16-bit program are counted in units of 16 bytes or
    /// more, so `start` can be past the first byte after it.
    pub unit: u64,
}

/// Where a program says that its Windows part starts.
pub(super) fn pe_offset(bytes: &[u8]) -> Option<u64> {
    if !bytes.starts_with(b"MZ") || bytes.len() < 64 {
        return None;
    }
    let offset = field(bytes, 60);
    (offset >= 64).then_some(offset)
}

// A stub may contain the PE magic without an image header. Recognize
// the combination of signature, section count and optional header
// layout before offering an outer view, even after a long DOS stub.
pub(super) const PE_PROBE: usize = 26;

pub(super) fn pe_header(header: &[u8]) -> bool {
    header.len() >= PE_PROBE
        && header.starts_with(b"PE\0\0")
        && word(header, 6) != 0
        && match word(header, 24) {
            0x10b => word(header, 20) >= 96,
            0x20b => word(header, 20) >= 112,
            _ => false,
        }
}

fn word(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn field(bytes: &[u8], at: usize) -> u64 {
    u64::from(u32::from_le_bytes([
        bytes[at],
        bytes[at + 1],
        bytes[at + 2],
        bytes[at + 3],
    ]))
}

/// `count` bytes at `at`, or `None` when the file does not have them.
fn read(reader: &mut BudgetReader, at: u64, count: usize) -> Result<Option<Vec<u8>>, ArchiveError> {
    if at
        .checked_add(count as u64)
        .is_none_or(|end| end > reader.len())
    {
        return Ok(None);
    }
    let mut bytes = vec![0; count];
    reader.read_at(at, &mut bytes)?;
    Ok(Some(bytes))
}

/// The bytes between a Windows program and its signature or the end of the
/// file. `None` when there are none, or the file is no Windows program.
pub(super) fn after(reader: &mut BudgetReader) -> Result<Option<Span>, ArchiveError> {
    find(reader, true)
}

/// The same for the programs that have sections. `None` for a 16-bit one.
pub(super) fn after_sections(reader: &mut BudgetReader) -> Result<Option<Span>, ArchiveError> {
    find(reader, false)
}

fn find(reader: &mut BudgetReader, segments: bool) -> Result<Option<Span>, ArchiveError> {
    let Some(offset) = read(reader, 0, 64)?.as_deref().and_then(pe_offset) else {
        return Ok(None);
    };
    let span = match read(reader, offset, 64)? {
        Some(header) if header.starts_with(b"NE") && segments => {
            end_of_segments(reader, offset, &header)?
        }
        Some(header) if pe_header(&header) => end_of_sections(reader, offset, &header)?,
        _ => None,
    };
    Ok(span.filter(|span| span.start < span.end))
}

/// Where the signature of a Windows program starts, when it is the last thing
/// in the file, as signing puts it.
pub(super) fn signature(reader: &mut BudgetReader) -> Result<Option<u64>, ArchiveError> {
    let Some(offset) = read(reader, 0, 64)?.as_deref().and_then(pe_offset) else {
        return Ok(None);
    };
    let Some(header) = read(reader, offset, 64)?.filter(|header| pe_header(header)) else {
        return Ok(None);
    };
    let span = end_of_sections(reader, offset, &header)?;
    Ok(span.filter(|span| span.signed).map(|span| span.end))
}

/// Where the section `name` of a Windows program is in the file, and its
/// length there.
pub(super) fn section(
    reader: &mut BudgetReader,
    name: &[u8; 8],
) -> Result<Option<(u64, u64)>, ArchiveError> {
    let Some(offset) = read(reader, 0, 64)?.as_deref().and_then(pe_offset) else {
        return Ok(None);
    };
    let Some(header) = read(reader, offset, 64)?.filter(|header| pe_header(header)) else {
        return Ok(None);
    };
    let sections = sections(reader, offset, &header)?.map(|(_, sections)| sections);
    Ok(sections.and_then(|sections| {
        sections
            .chunks(40)
            .find(|section| section.starts_with(name))
            .map(|section| (field(section, 20), field(section, 16)))
    }))
}

/// The place and the size of the first RCDATA resource that a Windows program
/// has under `name`.
#[cfg(not(arcforge_variant = "unpacker-free"))]
pub(super) fn data_resource(
    reader: &mut BudgetReader,
    name: &str,
) -> Result<Option<(u64, u64)>, ArchiveError> {
    const RCDATA: u64 = 10;
    /// The bit of a name that is text, and of a place that is a directory.
    const HIGH: u64 = 1 << 31;
    let Some(offset) = read(reader, 0, 64)?.as_deref().and_then(pe_offset) else {
        return Ok(None);
    };
    let Some(header) = read(reader, offset, 64)?.filter(|header| pe_header(header)) else {
        return Ok(None);
    };
    let Some((_, sections)) = sections(reader, offset, &header)? else {
        return Ok(None);
    };
    // The section with the resources has its name from every linker.
    let Some(section) = sections
        .as_chunks::<40>()
        .0
        .iter()
        .find(|section| section.starts_with(b".rsrc\0\0\0"))
    else {
        return Ok(None);
    };
    let (address, size, root) = (field(section, 12), field(section, 16), field(section, 20));
    let mut at = 0;
    for level in 0..3 {
        let Some(directory) = read(reader, root + at, 16)? else {
            return Ok(None);
        };
        let count = usize::from(word(&directory, 12)) + usize::from(word(&directory, 14));
        let Some(rows) = read(reader, root + at + 16, count * 8)? else {
            return Ok(None);
        };
        let mut next = None;
        for row in rows.as_chunks::<8>().0 {
            let (key, place) = (field(row, 0), field(row, 4));
            let fits = match level {
                0 => key == RCDATA,
                1 if key & HIGH != 0 => {
                    let text = root + (key & !HIGH);
                    let length = read(reader, text, 2)?.map_or(0, |bytes| word(&bytes, 0));
                    usize::from(length) == name.len()
                        && read(reader, text + 2, name.len() * 2)?.is_some_and(|text| {
                            text.as_chunks::<2>()
                                .0
                                .iter()
                                .map(|unit| u32::from(word(unit, 0)))
                                .eq(name.chars().map(u32::from))
                        })
                }
                1 => false,
                // The first language.
                _ => true,
            };
            if fits && (place & HIGH != 0) == (level < 2) {
                next = Some(place & !HIGH);
                break;
            }
        }
        match next {
            Some(place) => at = place,
            None => return Ok(None),
        }
    }
    let Some(data) = read(reader, root + at, 16)? else {
        return Ok(None);
    };
    let (start, length) = (field(&data, 0), field(&data, 4));
    let inside = start.checked_sub(address).filter(|start| {
        start + length <= size && root + start + length <= reader.len() && length > 0
    });
    Ok(inside.map(|start| (root + start, length)))
}

/// Where the table of the sections is, and its bytes.
fn sections(
    reader: &mut BudgetReader,
    offset: u64,
    header: &[u8],
) -> Result<Option<(u64, Vec<u8>)>, ArchiveError> {
    let table = offset + 24 + u64::from(word(header, 20));
    let sections = read(reader, table, 40 * usize::from(word(header, 6)))?;
    Ok(sections.map(|sections| (table, sections)))
}

fn end_of_sections(
    reader: &mut BudgetReader,
    offset: u64,
    header: &[u8],
) -> Result<Option<Span>, ArchiveError> {
    let optional = offset + 24;
    let Some((table, sections)) = sections(reader, offset, header)? else {
        return Ok(None);
    };
    let start = sections
        .chunks(40)
        .map(|section| (field(section, 20), field(section, 16)))
        .filter(|&(_, size)| size > 0)
        .map(|(at, size)| at + size)
        .max()
        .unwrap_or(table + sections.len() as u64);
    let mut span = Span {
        start,
        end: reader.len(),
        signed: false,
        unit: 1,
    };
    // The certificate table is the fifth data directory, after how many
    // there are. It is at the end of a signed file.
    let directories: u16 = if word(header, 24) == 0x20b { 112 } else { 96 };
    if word(header, 20) >= directories + 5 * 8
        && let Some(fields) = read(reader, optional + u64::from(directories) - 4, 4 + 5 * 8)?
        && field(&fields, 0) >= 5
    {
        let (at, size) = (field(&fields, 36), field(&fields, 40));
        if size > 0 && at >= start && at + size == span.end {
            span.end = at;
            span.signed = true;
        }
    }
    Ok(Some(span))
}

/// The segments and the resources of a 16-bit program, each in units of an
/// alignment that its header gives.
fn end_of_segments(
    reader: &mut BudgetReader,
    offset: u64,
    header: &[u8],
) -> Result<Option<Span>, ArchiveError> {
    let shift = |bits: u16| u32::from(bits.min(16));
    let units = shift(word(header, 0x32));
    let table = offset + u64::from(word(header, 0x22));
    let Some(segments) = read(reader, table, 8 * usize::from(word(header, 0x1c)))? else {
        return Ok(None);
    };
    let (mut start, mut unit) = (0, 1);
    for segment in segments.chunks(8) {
        let at = u64::from(word(segment, 0)) << units;
        if at == 0 {
            continue;
        }
        let mut end = at
            + match word(segment, 2) {
                0 => 0x1_0000,
                length => u64::from(length),
            };
        if word(segment, 4) & 0x100 != 0 {
            let Some(count) = read(reader, end, 2)? else {
                return Ok(None);
            };
            end += 2 + 8 * u64::from(word(&count, 0));
        }
        start = start.max(end);
    }
    let (resources, names) = (word(header, 0x24), word(header, 0x26));
    if resources < names {
        let table = offset + u64::from(resources);
        let Some(table) = read(reader, table, usize::from(names - resources))? else {
            return Ok(None);
        };
        let mut words = table
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| u16::from_le_bytes(pair));
        let units = shift(words.next().unwrap_or(0));
        // A type, how many it has, two words, and twelve bytes for each.
        while words.next().is_some_and(|kind| kind != 0) {
            let count = words.next().unwrap_or(0);
            words.nth(1);
            for _ in 0..count {
                let (Some(at), Some(length)) = (words.next(), words.next()) else {
                    return Ok(None);
                };
                words.nth(3);
                start = start.max((u64::from(at) << units) + (u64::from(length) << units));
                unit = 1 << units;
            }
        }
    }
    Ok(Some(Span {
        start,
        end: reader.len(),
        signed: false,
        unit,
    }))
}

#[cfg(all(test, not(arcforge_variant = "unpacker-free")))]
mod tests {
    use super::*;
    use crate::archive::installers::tests::{program, sixteen_bit_program};
    use crate::archive::members::test_support::Folder;
    use crate::archive::source::SourceWindow;
    use crate::archive::{ArchiveLimits, CancellationToken};

    fn read_with(
        bytes: &[u8],
        find: fn(&mut BudgetReader) -> Result<Option<Span>, ArchiveError>,
    ) -> Option<Span> {
        with_reader(bytes, find)
    }

    pub(super) fn with_reader<T>(
        bytes: &[u8],
        find: fn(&mut BudgetReader) -> Result<Option<T>, ArchiveError>,
    ) -> Option<T> {
        let folder = Folder::new();
        let file = std::fs::File::open(folder.write("test", bytes)).unwrap();
        let mut reader = BudgetReader::windowed(
            file,
            SourceWindow::whole(bytes.len() as u64),
            None,
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        );
        find(&mut reader).unwrap()
    }

    #[test]
    fn data_starts_after_the_last_section_and_ends_at_the_signature() {
        let mut bytes = program(b"");
        assert_eq!(read_with(&bytes, after), None);
        bytes.extend([7; 24]);
        let mut span = Span {
            start: 0x400,
            end: 0x418,
            signed: false,
            unit: 1,
        };
        assert_eq!(read_with(&bytes, after), Some(span));
        assert_eq!(read_with(&bytes, after_sections), Some(span));
        // The certificates are the last 8 bytes.
        let entry = 0x58 + 96 + 4 * 8;
        bytes[entry..entry + 4].copy_from_slice(&0x410_u32.to_le_bytes());
        bytes[entry + 4] = 8;
        span.end = 0x410;
        span.signed = true;
        assert_eq!(read_with(&bytes, after), Some(span));
        // A table that is not at the end is no signature.
        bytes[entry + 4] = 7;
        span.end = 0x418;
        span.signed = false;
        assert_eq!(read_with(&bytes, after), Some(span));
    }

    #[test]
    fn a_signature_is_the_last_thing_in_a_program() {
        let find = |bytes: &[u8]| with_reader(bytes, signature);
        let mut bytes = program(b"");
        let entry = 0x58 + 96 + 4 * 8;
        assert_eq!(find(&bytes), None);
        bytes.extend([7; 8]);
        bytes[entry..entry + 4].copy_from_slice(&0x400_u32.to_le_bytes());
        bytes[entry + 4] = 8;
        assert_eq!(find(&bytes), Some(0x400));
        // In the last section, or not up to the end.
        for (at, value) in [(entry, 0xf8), (entry + 4, 7), (entry + 4, 9)] {
            let mut changed = bytes.clone();
            changed[at] = value;
            if at == entry {
                changed[at + 1] = 3;
                changed[entry + 4] = 16;
            }
            assert_eq!(find(&changed), None);
        }
    }

    #[test]
    fn a_sixteen_bit_program_ends_with_its_last_segment_or_resource() {
        let mut bytes = sixteen_bit_program();
        bytes.resize(0x200, 7);
        let span = read_with(&bytes, after).unwrap();
        assert_eq!((span.start, span.end, span.unit), (0x150, 0x200, 16));
        assert_eq!(read_with(&bytes, after_sections), None);
    }

    #[test]
    fn changed_and_cut_headers_are_no_program_or_have_an_end() {
        for (original, end) in [(program(b""), 0x400), (sixteen_bit_program(), 0x150)] {
            let whole = [original, vec![7; 90]].concat();
            for at in 0..0x180 {
                for mask in [1, 0x80, 0xff] {
                    let mut bytes = whole.clone();
                    bytes[at] ^= mask;
                    if let Some(span) = read_with(&bytes, after) {
                        assert!(span.start < span.end && span.end <= bytes.len() as u64);
                    }
                }
            }
            for length in 0..end.min(0x180) {
                assert_eq!(read_with(&whole[..length], after), None, "{length}");
            }
        }
    }
}
