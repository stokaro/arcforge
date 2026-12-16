//! Unix `ar`: the common layout, and the two ways to store a name of more
//! than 16 bytes: a table of names (System V and GNU) or the first bytes of
//! the member's data (4.4BSD, which Apple uses).
//!
//! From ar(5) of FreeBSD and the description in the GNU Binutils manual
//! (docs/packages.md).

use super::super::ArchiveError;
use super::super::tar::input::TarInput;
use super::input::{Part, Window};
use super::model::{Body, Contents, Item, Kind, MAX_NAME, Owner, Section};
use super::opening::{Opening, read_sized};

mod aix;

pub(super) const MAGIC: &[u8; 8] = b"!<arch>\n";
const THIN: &[u8; 8] = b"!<thin>\n";
const AIX_SMALL: &[u8; 8] = b"<aiaff>\n";
pub(super) mod thin;

/// Whether a file that starts with `prefix` is an `ar` archive of any kind.
pub(super) fn is_archive(prefix: &[u8]) -> bool {
    prefix.starts_with(MAGIC)
        || prefix.starts_with(aix::MAGIC)
        || prefix.starts_with(THIN)
        || prefix.starts_with(AIX_SMALL)
}

const HEADER: u64 = 60;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LongNames {
    None,
    Gnu,
    Bsd,
}

/// What a member is for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Role {
    Member,
    /// `/` or `/SYM64/`: the symbols a linker looks up.
    Symbols,
    /// `//`: the names that do not fit their headers.
    Names,
}

/// A member's header.
#[derive(Debug)]
pub(super) struct Header {
    pub name: Vec<u8>,
    role: Role,
    pub offset: u64,
    pub data: Window,
    modified: Option<u64>,
    uid: Option<u64>,
    gid: Option<u64>,
    mode: Option<u64>,
    long_name: LongNames,
}

/// Every member, in order.
#[derive(Debug, Default)]
pub(super) struct Listing {
    pub members: Vec<Header>,
    pub damage: Option<String>,
}

/// A number padded with spaces. `Some(None)` is a field of spaces, which
/// GNU ar writes for its tables.
fn number(field: &[u8], radix: u32) -> Option<Option<u64>> {
    let text = std::str::from_utf8(field).ok()?.trim_matches(' ');
    if text.is_empty() {
        return Some(None);
    }
    if !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    u64::from_str_radix(text, radix).ok().map(Some)
}

/// Read the headers of the archive at the start of the file, passing the
/// data with seeks.
pub(super) fn list(
    opening: &Opening<'_>,
    input: &mut dyn TarInput,
) -> Result<Listing, ArchiveError> {
    let mut magic = [0; 8];
    input.read_full(&mut magic)?;
    if &magic == AIX_SMALL {
        return Err(ArchiveError::Unsupported(
            "this is an old AIX ar archive, which ArcForge does not read".into(),
        ));
    }
    let thin = &magic == THIN;
    if !thin && &magic != MAGIC {
        return Err(ArchiveError::InvalidArchive("not an ar archive".into()));
    }
    let mut listing = Listing::default();
    let mut names: Option<Vec<u8>> = None;
    while input.position() < opening.length {
        match next(opening, input, &mut names, thin) {
            Ok(header) => {
                opening.member()?;
                listing.members.push(header);
            }
            Err(ArchiveError::InvalidArchive(reason)) if !thin && !listing.members.is_empty() => {
                listing.damage = Some(reason);
                break;
            }
            Err(error) => return Err(error),
        }
        opening.report(&*input, false);
    }
    Ok(listing)
}

fn next(
    opening: &Opening<'_>,
    input: &mut dyn TarInput,
    names: &mut Option<Vec<u8>>,
    thin: bool,
) -> Result<Header, ArchiveError> {
    let offset = input.position();
    let invalid = |message: &str| {
        ArchiveError::InvalidArchive(format!("the ar header at byte {offset} {message}"))
    };
    let mut header = [0_u8; HEADER as usize];
    if input.read_full(&mut header)? != header.len() {
        return Err(invalid("is cut off"));
    }
    if &header[58..] != b"`\n" {
        return Err(invalid("does not end as one"));
    }
    let malformed = || invalid("has a malformed number");
    let modified = number(&header[16..28], 10).ok_or_else(malformed)?;
    let uid = number(&header[28..34], 10).ok_or_else(malformed)?;
    let gid = number(&header[34..40], 10).ok_or_else(malformed)?;
    let mode = number(&header[40..48], 8).ok_or_else(malformed)?;
    let size = number(&header[48..58], 10)
        .ok_or_else(malformed)?
        .ok_or_else(|| invalid("records no size"))?;
    let start = offset + HEADER;
    let field = header[..16]
        .iter()
        .rposition(|&byte| byte != b' ')
        .map_or(&header[..0], |last| &header[..=last]);
    // A thin member's size describes the referenced file. Only GNU
    // name and symbol tables occupy space after their headers.
    let external = thin && !matches!(field, b"/" | b"/SYM64/" | b"//");
    let mut data = if external {
        if field.contains(&b':') {
            return Err(ArchiveError::Unsupported(
                "a thin member inside another archive needs the original library".into(),
            ));
        }
        if !field
            .strip_prefix(b"/")
            .is_some_and(|at| !at.is_empty() && at.iter().all(u8::is_ascii_digit))
        {
            return Err(invalid("has no GNU thin name offset"));
        }
        Window {
            start: 0,
            length: size,
        }
    } else {
        Window::new(start, size, opening.length).ok_or_else(|| {
            ArchiveError::InvalidArchive(format!(
                "the ar member at byte {offset} declares {size} bytes, more than the file has"
            ))
        })?
    };
    let mut role = Role::Member;
    let mut long_name = LongNames::None;
    let name = if let Some(length) = field.strip_prefix(b"#1/") {
        // 4.4BSD: the name is the first bytes of the data, padded with zeros.
        let length = number(length, 10)
            .flatten()
            .filter(|&length| length <= size && length <= MAX_NAME)
            .ok_or_else(|| invalid("declares an impossible name length"))?;
        opening.charge(length)?;
        let mut name = read_sized(input, length)?;
        while name.last() == Some(&0) {
            name.pop();
        }
        data = Window {
            start: start + length,
            length: size - length,
        };
        long_name = LongNames::Bsd;
        name
    } else if matches!(field, b"/" | b"/SYM64/") {
        role = Role::Symbols;
        field.to_vec()
    } else if field == b"//" {
        role = Role::Names;
        // The table is charged as it is read; a second one replaces it.
        opening.charge(size)?;
        *names = Some(read_sized(input, size)?);
        field.to_vec()
    } else if let Some(at) = field
        .strip_prefix(b"/")
        .filter(|rest| rest.iter().all(u8::is_ascii_digit))
    {
        long_name = LongNames::Gnu;
        let at = number(at, 10)
            .flatten()
            .and_then(|at| usize::try_from(at).ok())
            .ok_or_else(|| invalid("has a malformed name offset"))?;
        let name = names
            .as_deref()
            .filter(|table| !thin || at == 0 || table.get(at - 1) == Some(&b'\n'))
            .and_then(|names| names.get(at..))
            .ok_or_else(|| invalid("names a place outside the name table"))?;
        // GNU ends a name with a slash and a line feed, Microsoft's tools
        // with a zero.
        let length = name
            .iter()
            .position(|&byte| byte == b'\n' || byte == 0)
            .ok_or_else(|| invalid("has a name without its end"))?;
        if thin && (name[length] != b'\n' || !name[..length].ends_with(b"/")) {
            return Err(invalid("has an incomplete thin archive name"));
        }
        let name = &name[..length];
        let name = name.strip_suffix(b"/").unwrap_or(name).to_vec();
        opening.charge(name.len() as u64)?;
        name
    } else {
        // System V ends a short name with a slash; BSD does not.
        field.strip_suffix(b"/").unwrap_or(field).to_vec()
    };
    // Go to the next header, at an even offset.
    let end = if external { start } else { start + size };
    let next = end + end % 2;
    let left = next.min(opening.length) - input.position();
    if input.skip(left)? != left {
        return Err(invalid("is cut off"));
    }
    Ok(Header {
        name,
        role,
        offset,
        data,
        modified,
        uid,
        gid,
        mode,
        long_name,
    })
}

impl Header {
    /// Whether the archive's own tables, which `ar t` does not list.
    pub(super) fn is_table(&self) -> bool {
        self.role != Role::Member
    }

    /// The member as an entry of the file's `part`.
    pub(super) fn item(&self, part: usize) -> Item {
        // A mode without type bits is a file's: ar holds nothing else.
        let mut item = Item::new(self.name.clone(), Kind::File);
        item.size = self.data.length;
        item.mode = self.mode.map(|mode| (mode & 0o7777) as u32);
        item.modified = self.modified.and_then(|time| i64::try_from(time).ok());
        item.owner = self.uid.map(Owner::id).unwrap_or_default();
        item.group = self.gid.map(Owner::id).unwrap_or_default();
        item.offset = self.offset;
        item.body = Body::Range {
            part,
            offset: self.data.start,
        };
        item.facts.push((
            "Name stored in",
            match self.long_name {
                LongNames::None => "Header",
                LongNames::Gnu => "GNU name table",
                LongNames::Bsd => "The member's data (BSD)",
            }
            .to_owned(),
        ));
        item
    }
}

pub(super) fn open(
    opening: &Opening<'_>,
    archive: &std::path::Path,
    sidecars: Option<&crate::archive::source::SidecarAccess>,
) -> Result<Contents, ArchiveError> {
    if opening.head.starts_with(aix::MAGIC) {
        return aix::open(opening);
    }
    let part = Part::stored(Window {
        start: 0,
        length: opening.length,
    });
    let mut input = opening.open(&part)?;
    let listing = list(opening, input.input())?;
    let mut contents = Contents::default();
    let uses = |kind| {
        listing
            .members
            .iter()
            .any(|member| member.long_name == kind)
    };
    let tables = |role| {
        listing
            .members
            .iter()
            .filter(|member| member.role == role)
            .map(|member| member.data.length)
            .collect::<Vec<_>>()
    };
    contents.fact(
        "Long names",
        match (uses(LongNames::Gnu), uses(LongNames::Bsd)) {
            (true, true) => "GNU and BSD",
            (true, false) => "GNU name table",
            (false, true) => "BSD, in the data",
            (false, false) => "None",
        },
    );
    if let [first, ..] = tables(Role::Symbols)[..] {
        contents.fact("Symbol table", format!("{first} bytes, not listed"));
    }
    if opening.head.starts_with(THIN) {
        return thin::attach(opening, archive, sidecars, listing.members, contents);
    }
    if let Some(damage) = &listing.damage {
        contents.damaged(format!(
            "the archive is damaged after {} members: {damage}",
            listing.members.len()
        ));
    }
    contents
        .checks
        .push("An ar archive records no check of its members' data.".into());
    contents.parts.push(part);
    contents.sections.push(Section::Items(
        listing
            .members
            .iter()
            .filter(|member| !member.is_table())
            .map(|member| member.item(0))
            .collect(),
    ));
    Ok(contents)
}
