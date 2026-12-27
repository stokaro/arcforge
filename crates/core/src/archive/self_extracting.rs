//! Archives of old formats after the program that unpacks them (#1051), and
//! cabinets behind or in one (#1119).
//!
//! The headers of a DOS, Windows, OS/2 or Linux program say where it ends,
//! and the archive starts there or a few bytes later. Old programs without
//! such headers are short, so their first 64 KiB are searched. Nothing is run.
//!
//! One search serves every format, so that an archive inside the first one
//! is never taken for it.

use std::fs::File;
use std::sync::Arc;

use super::program::pe_offset;
use super::provider::BudgetReader;
use super::registry::{ProgramArchive, ProgramSearch};
use super::source::{ReadMeter, ReadSource, SourceSlice, SourceWindow, group_digits};
use super::{
    ArchiveError, ArchiveLimits, CancellationToken, FormatDetail, ace, arc, arj, cab, lha, program,
    tar,
};

/// How far after a program its archive can start. ARJ puts 2 or 8 bytes of
/// its own between them, and Explzh up to 996.
const GAP: u64 = 4 * 1024;
/// How much of a program without a known end is searched.
const SEARCHED: u64 = 64 * 1024;
/// What can follow the end of an archive, from programs that sent or stored
/// files in blocks.
const PADDING: u64 = 512;
/// The longest header that a check of a start needs in memory.
const HEADER: usize = 4 * 1024;

mod script;
#[cfg(test)]
mod tests;
pub(super) use script::archive_starts;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Format {
    Ace,
    Arj,
    Lha,
    Arc,
    Cab,
}

/// Programs that say what they are and have no place for an archive in their
/// headers.
const OLD_PROGRAMS: [(&[u8], &str); 3] = [
    (b"\0\0\x03\xf3", "an Amiga program"),
    (b"HU\0", "an X68000 program"),
    (b"\x60\x1a", "an Atari program"),
];

/// What a file with these first bytes is, when it can be an old program that
/// nothing else recognizes. A `.COM` file is the bare code, so only its name
/// and the jump over its data tell. DOS also starts one that is named `.EXE`.
pub(super) fn old_program(name: &str, prefix: &[u8]) -> Option<&'static str> {
    let com = || {
        let extension = name.rsplit_once('.').map(|(_, extension)| extension)?;
        if !["com", "exe"]
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
        {
            return None;
        }
        match prefix.first()? {
            0xeb | 0xe9 => Some("a DOS program"),
            _ => (prefix.get(2..7) == Some(b"-pms-")).then_some("a CP/M program"),
        }
    };
    OLD_PROGRAMS
        .iter()
        .find(|(signature, _)| prefix.starts_with(signature))
        .map(|&(_, kind)| kind)
        .or_else(com)
}

/// What the program that starts with `prefix` runs on, when that is DOS or
/// OS/2. One for a DOS extender has a part of its own. In an old DOS program,
/// code is where the place of a second part would be.
pub(super) fn dos_or_os2(
    prefix: &[u8],
    source: &dyn ReadSource,
) -> Result<Option<&'static str>, ArchiveError> {
    if !prefix.starts_with(b"MZ") {
        return Ok(None);
    }
    let mut header = [0; 2];
    let read = match pe_offset(prefix) {
        Some(offset) if offset < source.len() => source.read_at(offset, &mut header)?,
        _ => 0,
    };
    Ok(match &header {
        b"PE" | b"NE" if read == 2 => None,
        b"LX" if read == 2 => Some("an OS/2 program"),
        _ => Some("a DOS program"),
    })
}

/// Whether [`find`] looks into a file that starts with `prefix`.
pub(super) fn can_follow(prefix: &[u8]) -> bool {
    prefix.starts_with(b"MZ")
        || prefix.starts_with(b"\x7fELF")
        || old_program("a.com", prefix).is_some()
}

/// The archive that starts at `at`, whose first bytes are `bytes`, and where
/// it ends. `sure` says that the program ends there, so one file is enough;
/// anywhere else the headers must lead to the end.
fn format(
    reader: &mut BudgetReader,
    at: u64,
    bytes: &[u8],
    sure: bool,
) -> Result<Option<(Format, u64)>, ArchiveError> {
    if arj::starts(bytes) {
        return Ok(Some((Format::Arj, reader.len())));
    }
    if let Some(length) = cab::length_behind_program(bytes, reader.len() - at) {
        return Ok(Some((Format::Cab, at + length)));
    }
    if ace::starts(reader, at, bytes)? {
        return Ok(Some((Format::Ace, reader.len())));
    }
    if let Some(end) = lha::archive_end(reader, at, bytes, sure)? {
        return Ok(Some((Format::Lha, end)));
    }
    let end = arc::archive_end(reader, at, bytes, sure)?;
    Ok(end.map(|end| (Format::Arc, end)))
}

/// Whether an archive of another format starts here, which can hold an old one.
fn is_other(bytes: &[u8]) -> bool {
    if tar::starts(bytes) {
        return true;
    }
    [
        &b"PK\x03\x04"[..],
        b"PK\x07\x08",
        b"Rar!\x1a\x07",
        b"RE\x7e\x5e",
        b"7z\xbc\xaf\x27\x1c",
        b"MSCF",
        b"!<arch>\n",
        b"070701",
        b"070702",
        b"070707",
    ]
    .iter()
    .any(|signature| bytes.starts_with(signature))
}

/// The end of a DOS program as its header gives it, in pages of 512 bytes.
fn dos_end(header: &[u8]) -> Option<u64> {
    let word = |at: usize| {
        Some(u64::from(u16::from_le_bytes([
            *header.get(at)?,
            *header.get(at + 1)?,
        ])))
    };
    let (last, pages) = (word(2)?, word(4)?);
    let unused = if last == 0 {
        0
    } else {
        512_u64.checked_sub(last)?
    };
    (pages * 512).checked_sub(unused).filter(|&end| end >= 28)
}

/// The end of a 32-bit program for DOS extenders (`LE`) or OS/2 (`LX`), whose
/// header is at `offset`. Its pages are the last thing in the file.
fn linear_end(reader: &mut BudgetReader, offset: u64) -> Result<Option<u64>, ArchiveError> {
    const HEADER: usize = 0x84;
    const PAGE: usize = 8;
    if reader.len().saturating_sub(offset) < HEADER as u64 {
        return Ok(None);
    }
    let mut header = [0; HEADER];
    reader.read_at(offset, &mut header)?;
    let field = |at: usize| {
        u64::from(u32::from_le_bytes([
            header[at],
            header[at + 1],
            header[at + 2],
            header[at + 3],
        ]))
    };
    let (pages, data) = (field(0x14), field(0x80));
    if pages == 0 {
        return Ok(None);
    }
    match &header[..2] {
        // Each page is whole but the last.
        b"LE" => Ok((pages - 1)
            .checked_mul(field(0x28))
            .and_then(|whole| whole.checked_add(data + field(0x2c)))),
        // A table has the place and the size of each page.
        b"LX" => {
            let (table, shift) = (offset + field(0x48), field(0x2c));
            let size = pages * PAGE as u64;
            if size > SEARCHED || shift > 31 || reader.len().saturating_sub(table) < size {
                return Ok(None);
            }
            let mut entries = vec![0; size as usize];
            reader.read_at(table, &mut entries)?;
            let end = entries.as_chunks::<PAGE>().0.iter().map(|page| {
                let place = u64::from(u32::from_le_bytes([page[0], page[1], page[2], page[3]]));
                match u16::from_le_bytes([page[4], page[5]]) {
                    0 => 0,
                    size => data + (place << shift) + u64::from(size),
                }
            });
            Ok(end.max())
        }
        _ => Ok(None),
    }
}

/// Where an archive can start: from the first place to the second, and the
/// end of the program when it is known.
type Place = (u64, u64, Option<u64>);

/// The places where the archive after this program can start.
fn places(reader: &mut BudgetReader) -> Result<Vec<Place>, ArchiveError> {
    let length = reader.len();
    let mut header = [0; 64];
    let count = usize::try_from(length).map_or(64, |length| length.min(64));
    reader.read_at(0, &mut header[..count])?;
    let header = &header[..count];
    let after = |end: u64| (end, end.saturating_add(GAP), Some(end));
    let mut places = Vec::new();
    if header.starts_with(b"MZ") {
        if let Some(span) = program::after(reader)? {
            // The end of a 16-bit program is rounded up.
            let (start, end, sure) = after(span.start);
            places.push((start.saturating_sub(span.unit - 1), end, sure));
        }
        if let Some(offset) = pe_offset(header) {
            places.extend(linear_end(reader, offset)?.map(after));
        }
        // A program with a Windows part has its DOS part in front, and some
        // count both in the header of the first.
        places.extend(dos_end(header).map(|end| match pe_offset(header) {
            Some(offset) if offset < length => (end, end + 1, Some(end)),
            _ => after(end),
        }));
    } else if header.starts_with(b"\x7fELF") {
        places.extend(program::end_of_object(reader)?.map(after));
    } else if old_program("a.com", header).is_some() {
        places.push((0, SEARCHED, None));
    }
    Ok(places)
}

/// The first archive that starts between `start` and `end`. `program_end` is
/// where the program ends, when that is known.
fn search(
    reader: &mut BudgetReader,
    (start, end, program_end): Place,
) -> Result<Option<(Format, u64)>, ArchiveError> {
    let length = reader.len();
    let end = end.min(length);
    if start >= end {
        return Ok(None);
    }
    let held = usize::try_from(end - start).expect("at most 64 KiB") + HEADER;
    let mut bytes = vec![0; held.min(usize::try_from(length - start).unwrap_or(held))];
    reader.read_at(start, &mut bytes)?;
    // An Amiga program holds its help text as an archive of its own. So where
    // the end of the program is not known, an archive that goes to the end of
    // the file comes first.
    let mut inside = None;
    let mut damaged = None;
    let mut at = start;
    while at < end {
        let bytes = &bytes[(at - start) as usize..];
        if let Some((format, after)) = format(reader, at, bytes, program_end == Some(at))? {
            // An archive is not opened from its second file on: that would
            // hide that the header of the first one is damaged.
            let first = match damaged {
                Some((damaged, next)) if next == at && format == Format::Lha => damaged,
                _ => at,
            };
            if program_end.is_some() || length.saturating_sub(after) <= PADDING {
                return Ok(Some((format, first)));
            }
            inside.get_or_insert((format, first));
            at = after;
        } else if is_other(bytes) {
            break;
        } else {
            if let Some(next) = lha::after_damaged(bytes) {
                damaged = Some((at, at.saturating_add(next)));
            }
            at += 1;
        }
    }
    Ok(inside)
}

/// The archive after the program that `reader` starts with, and where it
/// starts.
fn find(reader: &mut BudgetReader) -> Result<Option<(Format, u64)>, ArchiveError> {
    for place in places(reader)? {
        let found = search(reader, place)?;
        if found.is_some() {
            return Ok(found);
        }
    }
    cabinet_in_resources(reader)
}

/// The cabinet that a setup program of IExpress has among its resources.
fn cabinet_in_resources(reader: &mut BudgetReader) -> Result<Option<(Format, u64)>, ArchiveError> {
    let Some((at, size)) = program::data_resource(reader, "CABINET")? else {
        return Ok(None);
    };
    let mut header = vec![0; HEADER.min(size as usize)];
    reader.read_at(at, &mut header)?;
    let cabinet = cab::length_behind_program(&header, size);
    Ok(cabinet.map(|_| (Format::Cab, at)))
}

/// The cabinets behind the one at `start`, and the bytes that were read for
/// them. The setup programs of WiX have their own files in the first one, and
/// what they install in the next ones.
pub(super) fn next_cabinets(
    source: &Arc<dyn ReadSource>,
    start: u64,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
) -> Result<(Vec<u64>, u64), ArchiveError> {
    /// The signature of the program can be between two of them.
    const APART: u64 = 64 * 1024;
    const STEP: u64 = 4 * 1024;
    const MOST: usize = 1000;
    let mut reader = BudgetReader::over_source(Arc::clone(source), None, limits, cancel);
    let mut found = Vec::new();
    let mut bytes = Vec::new();
    let (mut at, mut searched) = (start, 0);
    while found.len() < MOST && at < reader.len() && searched <= APART {
        let room = reader.len() - at;
        bytes.resize(usize::try_from(room).unwrap_or(HEADER).min(HEADER), 0);
        reader.read_at(at, &mut bytes)?;
        let places = bytes.windows(4).enumerate();
        let next = places
            .filter(|(_, signature)| signature == b"MSCF")
            .find_map(|(place, _)| {
                let length = cab::length_behind_program(&bytes[place..], room - place as u64)?;
                Some((at + place as u64, length))
            });
        match next {
            Some((place, length)) => {
                found.extend((place != start).then_some(place));
                (at, searched) = (place + length, 0);
            }
            // A header can be cut here.
            None => (at, searched) = (at + STEP - 64, searched + STEP),
        }
    }
    Ok((found, reader.bytes_read()))
}

/// The search for detection, which serves all the formats at once.
pub(super) fn locate(
    file: &File,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
) -> Result<ProgramSearch, ArchiveError> {
    let window = SourceWindow::whole(file.metadata()?.len());
    let mut reader = BudgetReader::windowed(file.try_clone()?, window, None, limits, cancel);
    let found = find(&mut reader)?;
    Ok(ProgramSearch {
        bytes_read: reader.bytes_read(),
        archive: found.map_or(ProgramArchive::None, |(format, start)| {
            let format = match format {
                Format::Ace => ace::FORMAT,
                Format::Arj => arj::FORMAT,
                Format::Lha => lha::FORMAT,
                Format::Arc => arc::FORMAT,
                Format::Cab => cab::FORMAT,
            };
            ProgramArchive::Contents { format, start }
        }),
    })
}

/// An archive, and where it starts in its file.
pub(super) type Placed = (Arc<dyn ReadSource>, u64);

/// The archive of `format` after the program in `source`, and where it
/// starts: at `start` when detection found it, or else after a search.
pub(super) fn archive(
    source: Arc<dyn ReadSource>,
    format: Format,
    start: Option<u64>,
    meter: &ReadMeter,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
) -> Result<Option<Placed>, ArchiveError> {
    let start = match start {
        Some(start) => start,
        None => {
            let source = Arc::clone(&source);
            let meter = Some(meter.clone());
            let mut reader = BudgetReader::over_source(source, meter, limits, cancel);
            match find(&mut reader)? {
                Some((found, start)) if found == format => start,
                _ => return Ok(None),
            }
        }
    };
    let length = source
        .len()
        .checked_sub(start)
        .ok_or(ArchiveError::SourceChanged)?;
    let slice = SourceSlice::new(source, start, length)?;
    Ok(Some((Arc::new(slice), start)))
}

/// What Info shows for an archive that starts at `start` in its file.
pub(super) fn details(start: u64) -> Vec<FormatDetail> {
    if start == 0 {
        return Vec::new();
    }
    vec![
        FormatDetail::new("Self-extracting", "Yes".into()),
        FormatDetail::new("Archive starts at", format!("byte {}", group_digits(start))),
    ]
}
