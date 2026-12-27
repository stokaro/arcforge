//! File-backed ELF sections and Mach-O sections, including universal files.
//! Keep fat slice offsets relative to their own architecture's start.
use super::super::{ArchiveError, FormatDetail};
use super::index::{Index, Piece, Ranges, Span, bad, component};

/// The order of the bytes in the headers, and whether addresses have 64 bits.
#[derive(Clone, Copy)]
pub(in crate::archive) struct Order {
    little: bool,
    pub wide: bool,
}
impl Order {
    /// The order of an ELF file that starts with `b`.
    pub fn elf(b: &[u8]) -> Option<Self> {
        elf_header(b).then(|| Self {
            little: b[5] == 1,
            wide: b[4] == 2,
        })
    }
    fn number(self, bytes: &[u8], start: usize, width: usize) -> u64 {
        let field = &bytes[start..start + width];
        let push = |v: u64, &byte: &u8| (v << 8) | u64::from(byte);
        if self.little {
            field.iter().rev().fold(0, push)
        } else {
            field.iter().fold(0, push)
        }
    }
    pub fn half(self, b: &[u8], at: usize) -> u64 {
        self.number(b, at, 2)
    }
    pub fn word(self, b: &[u8], at: usize) -> u64 {
        self.number(b, at, 4)
    }
    pub fn address(self, b: &[u8], at: usize) -> u64 {
        self.number(b, at, if self.wide { 8 } else { 4 })
    }
    pub fn choose(self, small: usize, large: usize) -> usize {
        if self.wide { large } else { small }
    }
}
/// The order of a Mach-O file, or of a universal one, that starts with `b`.
pub(in crate::archive) fn mach_order(b: &[u8], fat: bool) -> Option<Order> {
    let magic = u32::from_be_bytes(b.get(..4)?.try_into().ok()?);
    let base: u32 = if fat { 0xcafe_babe } else { 0xfeed_face };
    for (wide, constant) in [(false, base), (true, base + 1)] {
        if magic == constant || magic == constant.swap_bytes() {
            return Some(Order {
                little: magic != constant,
                wide,
            });
        }
    }
    None
}

fn elf_header(b: &[u8]) -> bool {
    b.starts_with(b"\x7fELF")
        && b.len() >= 24
        && matches!(b[4], 1 | 2)
        && matches!(b[5], 1 | 2)
        && b[6] == 1
        && b[20..24]
            == if b[5] == 1 {
                1u32.to_le_bytes()
            } else {
                1u32.to_be_bytes()
            }
}

pub(super) fn sectionless(b: &[u8]) -> bool {
    let Some(o) = Order::elf(b) else {
        return false;
    };
    b.len() >= o.choose(52, 64)
        && o.address(b, o.choose(32, 40)) == 0
        && o.half(b, o.choose(48, 60)) == 0
}

pub(super) fn recognizes(b: &[u8]) -> bool {
    if b.len() < 28 {
        return elf_header(b);
    }
    if let Some(o) = mach_order(b, false) {
        let size = o.word(b, 20);
        return o.word(b, 4) != 0
            && o.word(b, 12) > 0
            && o.word(b, 16) <= size / 8
            && size.is_multiple_of(4)
            && (!o.wide || (b.len() >= 32 && o.word(b, 28) == 0));
    }
    // CAFEBABE also starts a Java class. Its version and constant pool
    // are not an architecture count and Mach CPU type.
    if let Some(o) = mach_order(b, true) {
        let cpu = o.word(b, 8);
        return o.word(b, 4) > 0
            && cpu >> 24 <= 2
            && matches!(cpu & 0xff_ffff, 6 | 7 | 8 | 10..=16 | 18);
    }
    elf_header(b)
}

pub(super) fn read(index: &mut Index<'_>, file: Span, b: &[u8]) -> Result<(), ArchiveError> {
    if let Some(o) = Order::elf(b) {
        return elf(index, file, b, o);
    }
    if let Some(o) = mach_order(b, true) {
        index.fact("Object", "Universal Mach-O");
        let count = o.word(b, 4);
        let width = if o.wide { 32 } else { 20 };
        let table = file.table(8, count, width)?;
        let mut spans = Ranges::default();
        spans.add(file.part(0, table.end())?)?;
        for i in 0..count {
            let item = index.read(table.part(i * width, width)?)?;
            let slice = file.part(o.address(&item, 8), o.address(&item, o.choose(12, 16)))?;
            let align = o.word(&item, o.choose(16, 24));
            if align >= 64 || slice.at % (1 << align) != 0 {
                return Err(bad("misaligned Mach-O slice"));
            }
            index.retain(64)?;
            spans.add(slice)?;
            mach(index, slice, Some((i + 1, o.word(&item, 0))))?;
        }
        Ok(())
    } else {
        index.fact("Object", "Mach-O");
        mach(index, file, None)
    }
}

fn mach(index: &mut Index<'_>, file: Span, slice: Option<(u64, u64)>) -> Result<(), ArchiveError> {
    let header = index.read(file.part(0, 28)?)?;
    let o = mach_order(&header, false).ok_or_else(|| bad("unknown Mach-O slice"))?;
    let cpu = o.word(&header, 4);
    let prefix = match slice {
        Some((_, expected)) if cpu != expected => return Err(bad("wrong CPU in universal file")),
        Some((i, _)) => format!("Slice {i} (0x{cpu:X})/"),
        None => String::new(),
    };
    let command_bytes = o.word(&header, 20);
    let commands = file.part(if o.wide { 32 } else { 28 }, command_bytes)?;
    let mut occupied = Ranges::default();
    occupied.add(file.part(0, commands.end() - file.at)?)?;
    let mut next = 0;
    let mut number = 0;
    for _ in 0..o.word(&header, 16) {
        let command = index.read(commands.part(next, 8)?)?;
        let size = o.word(&command, 4);
        if size < 8 || size % 4 != 0 {
            return Err(bad("Mach-O command length"));
        }
        let region = commands.part(next, size)?;
        next += size;
        let code = o.word(&command, 0);
        if !matches!(code, 1 | 0x19) {
            continue;
        }
        if (code == 0x19) != o.wide {
            return Err(bad("Mach-O segment width"));
        }
        let (fixed, stride) = if o.wide { (72, 80) } else { (56, 68) };
        let segment = index.read(region.part(0, fixed)?)?;
        let at = o.address(&segment, o.choose(32, 40));
        let stored = file.part(at, o.address(&segment, o.choose(36, 48)))?;
        let count = o.word(&segment, o.choose(48, 64));
        let rows = region.table(fixed, count, stride)?;
        for j in 0..count {
            let s = index.read(rows.part(j * stride, stride)?)?;
            let section_type = o.word(&s, o.choose(56, 64)) & 0xff;
            let size = o.address(&s, o.choose(36, 40));
            let offset = o.word(&s, o.choose(40, 48));
            if matches!(section_type, 1 | 0x0c | 0x12) || size == 0 {
                continue;
            }
            let span = stored.part(
                offset
                    .checked_sub(at)
                    .ok_or_else(|| bad("Mach-O section precedes segment"))?,
                size,
            )?;
            occupied.add(span)?;
            number += 1;
            let name = s[..16].split(|b| *b == 0).next().unwrap_or_default();
            index.raw(
                format!("{prefix}Sections/{number} {}", component(name)),
                name,
                span,
                vec![
                    FormatDetail::new("Machine", format!("0x{cpu:X}")),
                    FormatDetail::new(
                        "Segment",
                        component(s[16..32].split(|b| *b == 0).next().unwrap_or_default()),
                    ),
                ],
            )?;
        }
    }
    if next != command_bytes {
        return Err(bad("unused Mach-O command bytes"));
    }
    Ok(())
}

fn elf(index: &mut Index<'_>, file: Span, b: &[u8], o: Order) -> Result<(), ArchiveError> {
    let header = if o.wide { 64 } else { 52 };
    if b.len() < header || o.half(b, o.choose(40, 52)) != header as u64 {
        return Err(bad("ELF header length"));
    }
    let offset = o.address(b, o.choose(32, 40));
    let stride = o.half(b, o.choose(46, 58));
    let mut count = o.half(b, o.choose(48, 60));
    let mut names = o.half(b, o.choose(50, 62));
    if offset == 0 {
        return Err(ArchiveError::Unsupported(
            "This ELF file has no section table.".into(),
        ));
    }
    if stride != if o.wide { 64 } else { 40 } {
        return Err(bad("ELF section table"));
    }
    let table = file
        .len
        .checked_sub(offset)
        .filter(|len| *len >= stride)
        .ok_or_else(|| bad("the file ends before its section table"))?;
    let table = file.part(offset, table)?;
    // Numbers that do not fit into the header are in the first section, which
    // is no real one. Objects of C++ can have that many.
    let first = index.read(table.part(0, stride)?)?;
    if count == 0 {
        count = o.address(&first, o.choose(20, 32));
    }
    if names == 0xffff {
        names = o.word(&first, o.choose(24, 40));
    }
    let there = count.min(table.len / stride);
    if there < count {
        index.damaged(format!(
            "The file ends before {} of its {count} section records.",
            count - there
        ));
    }
    index.check_count(there)?;
    index.fact("Object", if o.wide { "ELF64" } else { "ELF32" });
    let range = |r: &[u8]| {
        file.part(
            o.address(r, o.choose(16, 24)),
            o.address(r, o.choose(20, 32)),
        )
    };
    // All names together, because they can share their ends.
    let mut strings = Vec::new();
    if names != 0 {
        let found = if names < there {
            range(&index.read(table.part(names * stride, stride)?)?).ok()
        } else {
            None
        };
        match found.filter(|span| span.len <= NAMES) {
            Some(span) => strings = index.read(span)?,
            None => {
                index.damaged("The names of the sections cannot be read. They have numbers.".into())
            }
        }
    }
    let held = strings.len() as u64;
    index.with_list(held, |index| {
        let mut row = 0;
        while row < there {
            let part = (there - row).min(ROWS);
            let rows = index.read(table.table(row * stride, part, stride)?)?;
            for (i, data) in rows.chunks_exact(stride as usize).enumerate() {
                let number = row + i as u64;
                let kind = o.word(data, 4);
                if number == 0 || matches!(kind, 0 | 8) {
                    continue;
                }
                let name = usize::try_from(o.word(data, 0)).unwrap_or(usize::MAX);
                let name = strings.get(name..).unwrap_or_default();
                let name = name.split(|b| *b == 0).next().unwrap_or_default();
                let path = format!("Sections/{number} {}", component(name));
                let details = vec![FormatDetail::new("ELF section type", kind.to_string())];
                let size = o.address(data, o.choose(20, 32));
                stored(index, path, name, range(data).ok(), size, details)?;
            }
            row += part;
        }
        Ok(())
    })
}

/// More bytes for the names of the sections are a wrong number.
const NAMES: u64 = 1 << 28;
/// How many section records are read at a time.
const ROWS: u64 = 1024;

/// List the bytes of a section, or say that the file does not have them.
pub(super) fn stored(
    index: &mut Index<'_>,
    path: String,
    name: &[u8],
    span: Option<Span>,
    size: u64,
    details: Vec<FormatDetail>,
) -> Result<(), ArchiveError> {
    let (at, piece) = match span {
        Some(span) => (span.at, Piece::Source(span)),
        None => {
            index.damaged(format!("The file ends before the data of “{path}”."));
            let piece = Piece::NotRead {
                reason: "The file ends before the end of this section.".into(),
                size: Some(size),
                damaged: true,
            };
            (0, piece)
        }
    };
    index.add(path, name, at, vec![piece], details).map(drop)
}
