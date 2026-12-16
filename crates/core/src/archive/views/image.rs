//! PE/COFF section tables and PI terse images. Only map an RVA inside
//! the physical bytes of one section. The certificate directory instead
//! uses a file offset, and never constitutes a signature check.
use super::super::{ArchiveError, FormatDetail};
use super::index::{Index, Ranges, Span, bad, component, le16, le32};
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
        let (&start, span) = self
            .by_rva
            .range(..=rva)
            .next_back()
            .ok_or_else(|| bad("unmapped resource address"))?;
        span.part(rva - start, size)
    }
}

/// COFF names longer than eight bytes use a decimal offset into the
/// string table after the symbol records. The leading size includes itself.
#[derive(Clone, Copy)]
struct Strings {
    symbols: Span,
    names: Span,
}
fn strings(index: &mut Index<'_>, whole: Span, b: &[u8]) -> Result<Option<Strings>, ArchiveError> {
    if le32(b, 8) == 0 {
        return Ok(None);
    }
    let symbols = whole.table(le32(b, 8), le32(b, 12), 18)?;
    let size = le32(&index.read(whole.part(symbols.end(), 4)?)?, 0);
    if size < 4 {
        return Err(bad("COFF string table size"));
    }
    Ok(Some(Strings {
        symbols,
        names: whole.part(symbols.end(), size)?,
    }))
}
fn coff_name(
    index: &mut Index<'_>,
    strings: Option<Strings>,
    digits: &[u8],
) -> Result<Vec<u8>, ArchiveError> {
    let offset = std::str::from_utf8(digits)
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|&v| v >= 4)
        .ok_or_else(|| bad("COFF section name offset"))?;
    let table = strings
        .ok_or_else(|| bad("COFF string table missing"))?
        .names;
    let mut name = Vec::new();
    let mut i = offset;
    while i < table.len {
        let part = index.read(table.part(i, (table.len - i).min(256))?)?;
        let n = part.iter().position(|&b| b == 0).unwrap_or(part.len());
        index.retain(n as u64)?;
        name.extend_from_slice(&part[..n]);
        if n < part.len() {
            return Ok(name);
        }
        i += n as u64;
    }
    Err(bad("unterminated COFF section name"))
}

enum Layout {
    Coff(Option<Strings>),
    Pe { headers: u64 },
    Te { removed: u64 },
}
fn sections(
    index: &mut Index<'_>,
    whole: Span,
    table: Span,
    layout: Layout,
) -> Result<Sections, ArchiveError> {
    let mut raw = Ranges::default();
    let mut mapped = Ranges::default();
    let first = match layout {
        Layout::Pe { headers } if headers < table.end() => return Err(bad("PE header length")),
        Layout::Pe { headers } => headers,
        _ => table.end(),
    };
    raw.add(whole.part(0, first)?)?;
    if let Layout::Coff(Some(table)) = layout {
        raw.add(table.symbols)?;
        raw.add(table.names)?;
    }
    let count = table.len / 40;
    index.check_count(count)?;
    index.retain(256 * count)?;
    let mut result = Sections {
        end: first,
        ..Default::default()
    };
    for i in 0..count {
        let row = index.read(table.part(40 * i, 40)?)?;
        let size = le32(&row, 16);
        let at = le32(&row, 20);
        let rva = le32(&row, 12);
        // Uninitialized COFF sections describe storage without file data.
        let empty = matches!(layout, Layout::Coff(_)) && at == 0 && le32(&row, 36) & 0x80 != 0;
        let span = if size == 0 || empty {
            whole.part(0, 0)?
        } else {
            let at = match layout {
                Layout::Te { removed } => at
                    .checked_sub(removed)
                    .ok_or_else(|| bad("TE stripped offset"))?,
                _ => at,
            };
            let span = whole.part(at, size)?;
            raw.add(span)?;
            result.end = result.end.max(span.end());
            span
        };
        let name = row[..8].split(|b| *b == 0).next().unwrap_or_default();
        let long;
        let name = if let (Layout::Coff(table), Some(digits)) = (&layout, name.strip_prefix(b"/")) {
            long = coff_name(index, *table, digits)?;
            &long[..]
        } else {
            name
        };
        let mut details = vec![FormatDetail::new(
            "Section record",
            format!("{} at byte {}", i + 1, table.at + i * 40),
        )];
        if !matches!(layout, Layout::Coff(_)) {
            let virtual_size = le32(&row, 8);
            let coverage = virtual_size.max(size);
            if coverage != 0 {
                mapped.add(Span::whole(1 << 32).part(rva, coverage)?)?;
                result.by_rva.insert(rva, span);
            }
            details.push(FormatDetail::new(
                "Relative virtual address",
                format!("0x{rva:X}"),
            ));
        }
        index.raw(
            format!("Sections/{} {}", i + 1, component(name)),
            name,
            span,
            details,
        )?;
    }
    Ok(result)
}

pub(super) fn object(index: &mut Index<'_>, whole: Span, b: &[u8]) -> Result<(), ArchiveError> {
    if is_te(b) {
        let removed = le16(b, 6)
            .checked_sub(40)
            .ok_or_else(|| bad("TE header length"))?;
        index.fact("Object", "UEFI terse image");
        sections(
            index,
            whole,
            whole.table(40, b[4].into(), 40)?,
            Layout::Te { removed },
        )?;
    } else {
        index.fact("Object", "COFF");
        let names = strings(index, whole, b)?;
        sections(
            index,
            whole,
            whole.table(20, le16(b, 2), 40)?,
            Layout::Coff(names),
        )?;
    }
    Ok(())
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
    let table = whole.table(optional.end(), le16(&header, 6), 40)?;
    let sections = sections(
        index,
        whole,
        table,
        Layout::Pe {
            headers: le32(&b, 60),
        },
    )?;
    let (rva, size) = directory(2);
    if size != 0 {
        let root = sections.map(rva, size)?;
        resources::read(index, &sections, root)?;
    }
    let (at, size) = directory(4);
    if size != 0 {
        if at < sections.end || at % 8 != 0 {
            return Err(bad("certificate table offset"));
        }
        whole.part(at, size)?;
        index.fact(
            "Certificate table",
            format!("{size} bytes at byte {at}. Signature not verified."),
        );
    }
    if sections.end < whole.end() {
        index.raw(
            "Overlay.bin".into(),
            b"overlay",
            whole.part(sections.end, whole.end() - sections.end)?,
            vec![FormatDetail::new(
                "Region",
                "All bytes after the last stored section, including any certificates.".into(),
            )],
        )?;
    }
    Ok(())
}
