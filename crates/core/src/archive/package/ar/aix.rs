//! AIX big archives order files by links, not by their position on disk.
//! See the format references in docs/packages.md.

use std::collections::BTreeMap;

use super::{
    ArchiveError, Contents, Header, LongNames, Opening, Part, Role, Section, Window, number,
};

pub(super) const MAGIC: &[u8; 8] = b"<bigaf>\n";
const FILE_HEADER: u64 = 128;
const MEMBER_HEADER: u64 = 112;

fn invalid(message: &str) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("AIX big archive: {message}"))
}

fn decimal(bytes: &[u8]) -> Result<u64, ArchiveError> {
    number(bytes, 10)
        .flatten()
        .ok_or_else(|| invalid("missing or malformed number"))
}

fn range(opening: &Opening<'_>, start: u64, len: u64) -> Result<Window, ArchiveError> {
    Window::new(start, len, opening.length)
        .ok_or_else(|| invalid("member extends beyond the archive"))
}

struct Chain<'a, 'b> {
    opening: &'a Opening<'b>,
    // Start -> end including header, name, data, and alignment.
    spans: BTreeMap<u64, u64>,
    previous: u64,
    next: u64,
}

impl Chain<'_, '_> {
    fn member(&mut self, role: Role) -> Result<Header, ArchiveError> {
        let offset = self.next;
        let opening = self.opening;
        opening.cancel.check()?;
        if offset < FILE_HEADER
            || !offset.is_multiple_of(2)
            || self
                .spans
                .range(..=offset)
                .next_back()
                .is_some_and(|(_, end)| *end > offset)
        {
            return Err(invalid(
                "member link is misaligned, cyclic, or overlaps another member",
            ));
        }
        let fixed = range(opening, offset, MEMBER_HEADER)?;
        let bytes = opening.read(fixed)?;
        let size = decimal(&bytes[..20])?;
        let next = decimal(&bytes[20..40])?;
        if decimal(&bytes[40..60])? != self.previous {
            return Err(invalid("inconsistent previous member link"));
        }
        let len = decimal(&bytes[108..112])?;
        if (len != 0) != (role == Role::Member) {
            return Err(invalid(
                "file and index names disagree with the member links",
            ));
        }
        // A four-digit name length cannot exceed 9999.
        let tail = range(opening, fixed.end(), len + len % 2 + 2)?;
        let mut name = opening.read(tail)?;
        if !name.ends_with(b"`\n") || name[..len as usize].contains(&0) {
            return Err(invalid("malformed member name or terminator"));
        }
        name.truncate(len as usize);
        let data = range(opening, tail.end(), size)?;
        let end = range(opening, data.end(), size % 2)?.end();
        if self.spans.range(offset..end).next().is_some() {
            return Err(invalid("overlapping members"));
        }
        let field = |raw: &[u8], base| {
            number(raw, base).ok_or_else(|| invalid("malformed member attributes"))
        };
        opening.charge(64)?;
        self.spans.insert(offset, end);
        self.previous = offset;
        self.next = next;
        Ok(Header {
            name,
            role,
            offset,
            data,
            modified: field(&bytes[60..72], 10)?,
            uid: field(&bytes[72..84], 10)?,
            gid: field(&bytes[84..96], 10)?,
            mode: field(&bytes[96..108], 8)?,
            long_name: LongNames::None,
        })
    }

    fn table(&mut self, offset: u64, role: Role) -> Result<Window, ArchiveError> {
        if self.next != offset {
            return Err(invalid("index link disagrees with the file header"));
        }
        Ok(self.member(role)?.data)
    }
}

/// Check the redundant member index against the chain. Never allocate from
/// the count in this table or use an index offset to supply member bytes.
fn check_members(
    opening: &Opening<'_>,
    index: Window,
    files: &[Header],
) -> Result<(), ArchiveError> {
    let bad = || invalid("member table disagrees with the file list");
    // Read one field at a time. A name has at most four digits of length.
    let mut part = opening.open(&Part::stored(index))?;
    let input = part.input();
    let mut field = [0; 20];
    for expected in std::iter::once(files.len() as u64).chain(files.iter().map(|file| file.offset))
    {
        if input.read_full(&mut field)? != field.len() || decimal(&field)? != expected {
            return Err(bad());
        }
    }
    let mut name = Vec::new();
    for file in files {
        name.resize(file.name.len() + 1, 0);
        if input.read_full(&mut name)? != name.len()
            || name.strip_suffix(&[0]) != Some(file.name.as_slice())
        {
            return Err(bad());
        }
    }
    if input.position() != index.length {
        return Err(bad());
    }
    Ok(())
}

pub(super) fn open(opening: &Opening<'_>) -> Result<Contents, ArchiveError> {
    let bytes = opening.read(range(opening, 0, FILE_HEADER)?)?;
    let table = decimal(&bytes[8..28])?;
    let symbols = [decimal(&bytes[28..48])?, decimal(&bytes[48..68])?];
    let first = decimal(&bytes[68..88])?;
    let last = decimal(&bytes[88..108])?;
    let free = decimal(&bytes[108..128])?;
    let mut chain = Chain {
        opening,
        spans: BTreeMap::new(),
        previous: 0,
        next: first,
    };
    let mut files = Vec::new();
    if first != 0 {
        while chain.next != table && chain.next != 0 {
            opening.member()?;
            files.push(chain.member(Role::Member)?);
        }
        if files.is_empty() || chain.previous != last || table == 0 {
            return Err(invalid("missing member or inconsistent last member"));
        }
        check_members(opening, chain.table(table, Role::Names)?, &files)?;
    } else if table != 0 || last != 0 {
        return Err(invalid("missing first member"));
    }
    let mut contents = Contents::default();
    contents.fact("Layout", "AIX big archive");
    for (offset, label) in symbols
        .into_iter()
        .zip(["32-bit symbol table", "64-bit symbol table"])
    {
        if offset == 0 {
            continue;
        }
        let data = chain.table(offset, Role::Symbols)?;
        contents.fact(label, format!("{} bytes, not listed", data.length));
    }
    if chain.next != 0 {
        return Err(invalid("unexpected link after the final table"));
    }
    if free != 0 {
        if free < FILE_HEADER
            || free >= opening.length
            || chain
                .spans
                .range(..=free)
                .next_back()
                .is_some_and(|(_, end)| *end > free)
        {
            return Err(invalid(
                "free list starts inside a member or outside the archive",
            ));
        }
        return Err(ArchiveError::Unsupported(
            "an AIX big archive with a free list needs to be compacted first".into(),
        ));
    }
    contents.checks.push("The AIX member links, extents and index are checked. The archive records no member data checksums.".into());
    contents.parts.push(Part::stored(Window {
        start: 0,
        length: opening.length,
    }));
    contents.sections.push(Section::Items(
        files.iter().map(|member| member.item(0)).collect(),
    ));
    Ok(contents)
}
