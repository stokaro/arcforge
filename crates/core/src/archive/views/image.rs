//! PE/COFF section tables and PI terse images. Only map an RVA inside
//! the physical bytes of one section. The certificate directory instead
//! uses a file offset, and never constitutes a signature check.
use super::super::{ArchiveError, FormatDetail};
use super::disk::apart;
use super::index::{Index, Span, bad, component, le16, le32};
use super::objects::stored;
use super::resources;
use std::collections::BTreeMap;

fn machine(id: u64) -> bool {
    matches!(
        id,
        0x14c | 0x8664 | 0x1c0 | 0x1c2 | 0x1c4 | 0xaa64 | 0x200 | 0x5032 | 0x5064 | 0x6264
    )
}
pub(super) fn is_coff(b: &[u8]) -> bool {
    // Standard objects only. Exclude import records, bigobj and images.
    b.len() >= 60
        && machine(le16(b, 0))
        && le16(b, 2) > 0
        && le16(b, 16) == 0
        && (le32(b, 8) == 0 && le32(b, 12) == 0 || le32(b, 8) >= 20 + 40 * le16(b, 2))
        && b[20] != 0
}
/// A COFF object with more than 65,279 sections, as `/bigobj` and `-mbig-obj`
/// make for C++. It starts with the mark of a record without a machine, a
/// version and a GUID of its own.
pub(super) fn is_big_coff(b: &[u8]) -> bool {
    b.len() >= BIG_HEADER as usize
        && b.starts_with(&[0, 0, 0xff, 0xff])
        && le16(b, 4) >= 2
        && machine(le16(b, 6))
        && b[12..28]
            == [
                0xc7, 0xa1, 0xba, 0xd1, 0xee, 0xba, 0xa9, 0x4b, 0xaf, 0x20, 0xfa, 0xf6, 0x6a, 0xa4,
                0xdc, 0xb8,
            ]
}
const BIG_HEADER: u64 = 56;

pub(super) fn is_te(b: &[u8]) -> bool {
    b.len() >= 40 && b.starts_with(b"VZ") && machine(le16(b, 2)) && b[4] > 0
}

#[derive(Default)]
pub(super) struct Sections {
    by_rva: BTreeMap<u64, Span>,
    end: u64,
}

impl Sections {
    pub fn map(&self, rva: u64, size: u64) -> Result<Span, ArchiveError> {
        self.by_rva
            .range(..=rva)
            .rev()
            .find_map(|(start, span)| span.part(rva - start, size).ok())
            .ok_or_else(|| bad("unmapped resource address"))
    }
}

/// The names behind `count` symbols of `width` bytes at `at`. An image can say
/// that it has symbols when they were stripped.
fn strings(
    index: &mut Index<'_>,
    whole: Span,
    (at, count, width): (u64, u64, u64),
) -> Result<Option<Span>, ArchiveError> {
    if at == 0 {
        return Ok(None);
    }
    let Ok(symbols) = whole.table(at, count, width) else {
        return Ok(None);
    };
    let Ok(head) = whole.part(symbols.end() - whole.at, 4) else {
        return Ok(None);
    };
    let size = le32(&index.read(head)?, 0);
    // The strings come last, so a cut file has a part of them.
    let there = size.min(whole.end() - symbols.end());
    if size < 4 {
        return Ok(None);
    }
    whole.part(symbols.end() - whole.at, there).map(Some)
}

/// A name of more than eight bytes: "/" and its place among the strings as a
/// decimal number, or "//" and the place in base64 when that has more than
/// seven digits.
fn long_name(
    index: &mut Index<'_>,
    strings: Option<Span>,
    short: &[u8],
) -> Result<Option<Vec<u8>>, ArchiveError> {
    let (Some(strings), Some(digits)) = (strings, short.strip_prefix(b"/")) else {
        return Ok(None);
    };
    let at = if let Some(digits) = digits.strip_prefix(b"/") {
        digits.iter().try_fold(0u64, |value, digit| {
            let digit = match digit {
                b'A'..=b'Z' => digit - b'A',
                b'a'..=b'z' => digit - b'a' + 26,
                b'0'..=b'9' => digit - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => return None,
            };
            Some(value << 6 | u64::from(digit))
        })
    } else {
        std::str::from_utf8(digits)
            .ok()
            .and_then(|s| s.parse().ok())
    };
    let Some(mut at) = at.filter(|at| (4..strings.len).contains(at)) else {
        return Ok(None);
    };
    let mut name = Vec::new();
    while at < strings.len {
        let part = index.read(strings.part(at, (strings.len - at).min(256))?)?;
        let n = part.iter().position(|&b| b == 0).unwrap_or(part.len());
        name.extend_from_slice(&part[..n]);
        if n < part.len() || name.len() >= LONGEST_NAME {
            return Ok(Some(name));
        }
        at += n as u64;
    }
    Ok(None)
}
/// Names of C++ can have thousands of bytes. This is a bound for a wrong table.
const LONGEST_NAME: usize = 1 << 16;

enum Layout {
    Coff,
    Pe { headers: u64 },
    Te { removed: u64 },
}

/// List the sections of a table that can be cut off.
fn sections(
    index: &mut Index<'_>,
    whole: Span,
    (at, count): (u64, u64),
    layout: &Layout,
    strings: Option<Span>,
) -> Result<Sections, ArchiveError> {
    let there = count.min(whole.len.saturating_sub(at) / 40);
    if there < count {
        index.damaged(format!(
            "The file ends before {} of its {count} section records.",
            count - there
        ));
    }
    let table = whole.table(at.min(whole.len), there, 40)?;
    index.check_count(there)?;
    let mut result = Sections {
        end: match layout {
            Layout::Pe { headers } => (*headers).max(table.end()).min(whole.end()),
            _ => table.end(),
        },
        ..Default::default()
    };
    let mut unnamed = 0;
    for i in 0..there {
        let row = index.read(table.part(40 * i, 40)?)?;
        let size = le32(&row, 16);
        let at = le32(&row, 20);
        let rva = le32(&row, 12);
        // Uninitialized COFF sections describe storage without file data.
        let empty = matches!(layout, Layout::Coff) && at == 0 && le32(&row, 36) & 0x80 != 0;
        let span = if size == 0 || empty {
            Some(whole.part(0, 0)?)
        } else {
            let at = match layout {
                Layout::Te { removed } => at.checked_sub(*removed),
                _ => Some(at),
            };
            at.and_then(|at| whole.part(at, size).ok())
        };
        match span {
            Some(span) if span.len != 0 => result.end = result.end.max(span.end()),
            // The rest of the file belongs to a section that goes on behind it.
            None if at < whole.len => result.end = whole.end(),
            _ => {}
        }
        let short = row[..8].split(|b| *b == 0).next().unwrap_or_default();
        let long = long_name(index, strings, short)?;
        unnamed += u64::from(long.is_none() && short.starts_with(b"/"));
        let name = long.as_deref().unwrap_or(short);
        let mut details = vec![FormatDetail::new(
            "Section record",
            format!("{} at byte {}", i + 1, table.at + i * 40),
        )];
        if !matches!(layout, Layout::Coff) {
            if let Some(span) = span {
                index.retain(64)?;
                let known = result.by_rva.entry(rva).or_insert(span);
                if known.len < span.len {
                    *known = span;
                }
            }
            details.push(FormatDetail::new(
                "Relative virtual address",
                format!("0x{rva:X}"),
            ));
        }
        let path = format!("Sections/{} {}", i + 1, component(name));
        stored(index, path, name, span, size, details)?;
    }
    // A program can lose the strings when its symbols are removed.
    if unnamed != 0 && matches!(layout, Layout::Coff) {
        index.damaged(match unnamed {
            1 => "The name of one section cannot be read.".into(),
            count => format!("The names of {count} sections cannot be read."),
        });
    }
    Ok(result)
}

pub(super) fn object(index: &mut Index<'_>, whole: Span, b: &[u8]) -> Result<(), ArchiveError> {
    let (table, layout, strings) = if is_te(b) {
        let removed = le16(b, 6)
            .checked_sub(40)
            .ok_or_else(|| bad("TE header length"))?;
        index.fact("Object", "UEFI terse image");
        ((40, b[4].into()), Layout::Te { removed }, None)
    } else if is_big_coff(b) {
        index.fact("Object", "COFF with many sections");
        let symbols = (le32(b, 48), le32(b, 52), 20);
        let strings = strings(index, whole, symbols)?;
        ((BIG_HEADER, le32(b, 44)), Layout::Coff, strings)
    } else {
        index.fact("Object", "COFF");
        let strings = strings(index, whole, (le32(b, 8), le32(b, 12), 18))?;
        ((20, le16(b, 2)), Layout::Coff, strings)
    };
    sections(index, whole, table, &layout, strings).map(drop)
}

pub(super) fn pe(index: &mut Index<'_>, whole: Span, at: u64) -> Result<(), ArchiveError> {
    let header = index.read(whole.part(at, 24)?)?;
    if !header.starts_with(b"PE\0\0") || le16(&header, 6) == 0 {
        return Err(bad("PE header"));
    }
    let optional = whole.part(at + 24, le16(&header, 20))?;
    let b = index.read(optional)?;
    let start = match b.get(..2) {
        Some([0x0b, 1]) => 96,
        Some([0x0b, 2]) => 112,
        _ => {
            return Err(ArchiveError::Unsupported(
                "Unknown PE optional header layout.".into(),
            ));
        }
    };
    if b.len() < start {
        return Err(bad("short PE optional header"));
    }
    let dirs = le32(&b, start - 4);
    optional.table(start as u64, dirs, 8)?;
    let directory = |id: usize| {
        if id as u64 >= dirs {
            (0, 0)
        } else {
            let i = start + 8 * id;
            (le32(&b, i), le32(&b, i + 4))
        }
    };
    index.fact("Object", if start == 96 { "PE32" } else { "PE32+" });
    index.fact("Machine", format!("0x{:04X}", le16(&header, 4)));
    // Programs of MinGW and EDK II have the names of their debug sections among
    // the strings, as an object has.
    let strings = strings(index, whole, (le32(&header, 12), le32(&header, 16), 18))?;
    let layout = Layout::Pe {
        headers: le32(&b, 60),
    };
    let table = (optional.end() - whole.at, le16(&header, 6));
    let sections = sections(index, whole, table, &layout, strings)?;
    let (rva, size) = directory(2);
    if size != 0 {
        let found = sections
            .map(rva, size)
            .and_then(|root| resources::read(index, &sections, root));
        if let Err(problem) = apart(found)? {
            index.damaged(format!(
                "The resources of the program cannot be read as a whole. {}",
                problem.reason
            ));
        }
    }
    let (at, size) = directory(4);
    if size != 0 {
        if whole.part(at, size).is_ok() {
            index.fact(
                "Certificate table",
                format!("{size} bytes at byte {at}. Signature not verified."),
            );
        } else {
            index.damaged("The file ends before its certificates.".into());
        }
    }
    if sections.end < whole.end() {
        index.raw(
            super::OVERLAY.into(),
            b"overlay",
            whole.part(sections.end - whole.at, whole.end() - sections.end)?,
            vec![FormatDetail::new(
                "Region",
                "All bytes after the last stored section, including any certificates.".into(),
            )],
        )?;
    }
    Ok(())
}
