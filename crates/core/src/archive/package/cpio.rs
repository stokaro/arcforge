//! CPIO: the SVR4 (`newc`) layout and the same with sums (`crc`), the
//! portable ASCII layout (`odc`), the old binary layout in both byte orders,
//! and the headers RPM writes without names.
//!
//! From cpio(5) of FreeBSD and libarchive, and the RPM payload reader's
//! description of its stripped headers (docs/packages.md lists them).

use std::collections::HashMap;
use std::sync::Arc;

use super::super::stream::StreamFormat;
use super::super::tar::input::TarInput;
use super::super::tar::part;
use super::super::{ArchiveError, data_of_input};
use super::digest::Check;
use super::input::{Layer, Part, PartInput, Window};
use super::model::{Body, Contents, Item, Kind, MAX_NAME, Owner, Section};
use super::opening::{Opening, read_sized};

/// The name of the member that ends an archive.
const TRAILER: &[u8] = b"TRAILER!!!";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Layout {
    Newc,
    Crc,
    Odc,
    BinaryLittle,
    BinaryBig,
    /// RPM's: the number of a file in the package header, and nothing else.
    Stripped,
}

impl Layout {
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Newc => "SVR4 (newc)",
            Self::Crc => "SVR4 with sums (crc)",
            Self::Odc => "Portable ASCII (odc)",
            Self::BinaryLittle => "Old binary, little-endian",
            Self::BinaryBig => "Old binary, big-endian",
            Self::Stripped => "RPM, without names",
        }
    }

    /// The layout of a header that starts with `bytes`.
    fn of(bytes: &[u8]) -> Option<Self> {
        Some(match bytes {
            [0xc7, 0x71, ..] => Self::BinaryLittle,
            [0x71, 0xc7, ..] => Self::BinaryBig,
            [b'0', b'7', b'0', b'7', b'0', b'1', ..] => Self::Newc,
            [b'0', b'7', b'0', b'7', b'0', b'2', ..] => Self::Crc,
            [b'0', b'7', b'0', b'7', b'0', b'7', ..] => Self::Odc,
            [b'0', b'7', b'0', b'7', b'0', b'X', ..] => Self::Stripped,
            _ => return None,
        })
    }

    const fn header_size(self) -> usize {
        match self {
            Self::Newc | Self::Crc => 110,
            Self::Odc => 76,
            Self::BinaryLittle | Self::BinaryBig => 26,
            Self::Stripped => 14,
        }
    }

    /// What a header with its name, and the data, are padded to.
    const fn alignment(self) -> u64 {
        match self {
            Self::Newc | Self::Crc | Self::Stripped => 4,
            Self::Odc => 1,
            Self::BinaryLittle | Self::BinaryBig => 2,
        }
    }
}

/// A header's fields.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct Fields {
    inode: u64,
    device: (u32, u32),
    mode: u32,
    uid: u64,
    gid: u64,
    links: u32,
    modified: u64,
    size: u64,
    special: (u32, u32),
    name_size: u64,
    sum: u32,
    /// The file's number, of a header without names.
    index: u32,
}

/// Read the fields of `header`, which has the layout's size. `None` when a
/// number is not one.
fn fields(layout: Layout, header: &[u8]) -> Option<Fields> {
    let digits = |at: usize, length: usize, radix: u32| {
        let text = std::str::from_utf8(&header[at..at + length]).ok()?;
        // `from_str_radix` takes a sign, which a header never has.
        if !text.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
            return None;
        }
        u64::from_str_radix(text, radix).ok()
    };
    Some(match layout {
        Layout::Newc | Layout::Crc => {
            let field = |index: usize| digits(6 + index * 8, 8, 16);
            let small = |index| field(index).map(|value| value as u32);
            Fields {
                inode: field(0)?,
                mode: small(1)?,
                uid: field(2)?,
                gid: field(3)?,
                links: small(4)?,
                modified: field(5)?,
                size: field(6)?,
                device: (small(7)?, small(8)?),
                special: (small(9)?, small(10)?),
                name_size: field(11)?,
                sum: small(12)?,
                index: 0,
            }
        }
        Layout::Odc => {
            let field = |at, length| digits(at, length, 8);
            let pair = |at| field(at, 6).map(|value| split_device(value as u32));
            Fields {
                device: pair(6)?,
                inode: field(12, 6)?,
                mode: field(18, 6)? as u32,
                uid: field(24, 6)?,
                gid: field(30, 6)?,
                links: field(36, 6)? as u32,
                special: pair(42)?,
                modified: field(48, 11)?,
                name_size: field(59, 6)?,
                size: field(65, 11)?,
                sum: 0,
                index: 0,
            }
        }
        Layout::BinaryLittle | Layout::BinaryBig => {
            let short = |index: usize| {
                let bytes = [header[index * 2], header[index * 2 + 1]];
                match layout {
                    Layout::BinaryLittle => u16::from_le_bytes(bytes),
                    _ => u16::from_be_bytes(bytes),
                }
            };
            // A long is two shorts, the upper one first in either order.
            let long = |index| u64::from(short(index)) << 16 | u64::from(short(index + 1));
            Fields {
                device: split_device(short(1).into()),
                inode: short(2).into(),
                mode: short(3).into(),
                uid: short(4).into(),
                gid: short(5).into(),
                links: short(6).into(),
                special: split_device(short(7).into()),
                modified: long(8),
                name_size: short(10).into(),
                size: long(11),
                sum: 0,
                index: 0,
            }
        }
        Layout::Stripped => Fields {
            index: digits(6, 8, 16)? as u32,
            ..Fields::default()
        },
    })
}

/// A 16-bit device number: major and minor bytes.
const fn split_device(device: u32) -> (u32, u32) {
    (device >> 8, device & 0xff)
}

fn padding(length: u64, alignment: u64) -> u64 {
    (alignment - length % alignment) % alignment
}

/// Whether `prefix` starts with the header of a CPIO member. Two of the
/// layouts start with two bytes that other files have too, so the fields
/// must make sense as well.
pub(super) fn looks_like_header(prefix: &[u8]) -> bool {
    let Some(layout) = Layout::of(prefix).filter(|layout| *layout != Layout::Stripped) else {
        return false;
    };
    let size = layout.header_size();
    let Some(fields) = prefix.get(..size).and_then(|header| fields(layout, header)) else {
        return false;
    };
    if fields.name_size < 2 || fields.name_size > MAX_NAME {
        return false;
    }
    let name = &prefix[size..];
    let length = fields.name_size as usize;
    let named = match name.get(..length) {
        Some(name) => name[length - 1] == 0 && !name[..length - 1].contains(&0),
        // The name goes on after the prefix. Two bytes of magic are not
        // enough to believe that.
        None => layout.alignment() != 2 && !name.contains(&0),
    };
    named && (name.starts_with(TRAILER) || !matches!(Kind::of_mode(fields.mode), Kind::Other(_)))
}

/// A member as the archive stores it.
#[derive(Clone, Debug)]
pub(super) struct Member {
    pub layout: Layout,
    pub header_offset: u64,
    pub data_offset: u64,
    /// The file's number, for a header without names.
    pub index: u32,
    pub name: Vec<u8>,
    /// A symbolic link's target, which is its data.
    pub target: Vec<u8>,
    pub size: u64,
    inode: u64,
    device: (u32, u32),
    mode: u32,
    uid: u64,
    gid: u64,
    links: u32,
    modified: u64,
    special: (u32, u32),
    sum: u32,
}

/// Every member before the trailer.
#[derive(Debug, Default)]
pub(super) struct Listing {
    pub members: Vec<Member>,
    /// Why the members after the listed ones could not be read.
    pub damage: Option<String>,
    /// The offset after the trailer.
    pub end: u64,
    /// Bytes other than zeros follow the trailer.
    pub trailing: bool,
}

/// The size of the file with this number, for headers without names: an
/// RPM's payload leaves it to the package header.
pub(super) type Sizes<'a> = &'a dyn Fn(u32) -> Option<u64>;

/// Read every member of the archive `input` holds. Damage after the first
/// member ends the listing with the members before it.
pub(super) fn list(
    opening: &Opening<'_>,
    input: &mut dyn TarInput,
    decoded: bool,
    sizes: Option<Sizes<'_>>,
) -> Result<Listing, ArchiveError> {
    let mut listing = Listing::default();
    loop {
        match next(opening, input, sizes, &mut |input| {
            opening.report(input, decoded)
        }) {
            Ok(Some(member)) => {
                opening.member()?;
                listing.members.push(member);
            }
            Ok(None) => {
                listing.end = input.position();
                listing.trailing =
                    !zeros_to_end(input, &mut |input| opening.report(input, decoded))?;
                break;
            }
            Err(ArchiveError::InvalidArchive(reason)) if !listing.members.is_empty() => {
                listing.end = input.position();
                listing.damage = Some(reason);
                break;
            }
            Err(error) => return Err(error),
        }
        opening.report(input, decoded);
    }
    Ok(listing)
}

/// Read the member at `input`, and pass its data. `None` at the trailer.
fn next(
    opening: &Opening<'_>,
    input: &mut dyn TarInput,
    sizes: Option<Sizes<'_>>,
    step: &mut dyn FnMut(&dyn TarInput),
) -> Result<Option<Member>, ArchiveError> {
    let header_offset = input.position();
    let invalid = |message: &str| {
        ArchiveError::InvalidArchive(format!("the CPIO header at byte {header_offset} {message}"))
    };
    let cut = || invalid("is cut off");
    let mut header = [0_u8; 110];
    // The shortest header says which layout it is.
    if input.read_full(&mut header[..14])? != 14 {
        return Err(cut());
    }
    let layout = Layout::of(&header).ok_or_else(|| invalid("has no CPIO magic"))?;
    let header_size = layout.header_size();
    if input.read_full(&mut header[14..header_size])? != header_size - 14 {
        return Err(cut());
    }
    let mut fields =
        fields(layout, &header[..header_size]).ok_or_else(|| invalid("has a malformed number"))?;
    let mut name = Vec::new();
    if layout == Layout::Stripped {
        let Some(sizes) = sizes else {
            return Err(invalid("has no name, which only an RPM can resolve"));
        };
        if fields.index == u32::MAX {
            return Ok(None);
        }
        fields.size = sizes(fields.index)
            .ok_or_else(|| invalid("names a file the package header does not have"))?;
    } else {
        if fields.name_size == 0 || fields.name_size > MAX_NAME {
            return Err(invalid("declares an impossible name length"));
        }
        opening.charge(fields.name_size)?;
        name = read_sized(input, fields.name_size)?;
        if name.pop() != Some(0) {
            return Err(invalid("has a name without its end"));
        }
    }
    let alignment = layout.alignment();
    let pad = padding(input.position() - header_offset, alignment);
    pass(input, pad, cut, step)?;
    if name == TRAILER && fields.size == 0 && layout != Layout::Stripped {
        return Ok(None);
    }
    let data_offset = input.position();
    let kind = Kind::of_mode(fields.mode);
    let mut target = Vec::new();
    if kind == Kind::Symlink && layout != Layout::Stripped {
        if fields.size > MAX_NAME {
            return Err(invalid("declares an impossible link target length"));
        }
        opening.charge(fields.size)?;
        target = read_sized(input, fields.size)?;
        // Some writers count a byte of zero as part of the target.
        while target.last() == Some(&0) {
            target.pop();
        }
    } else {
        let cut = || {
            ArchiveError::InvalidArchive(format!(
                "the archive ends inside the data of the CPIO member at byte {header_offset}"
            ))
        };
        pass(input, fields.size, cut, step)?;
    }
    pass(input, padding(fields.size, alignment), cut, step)?;
    Ok(Some(Member {
        layout,
        header_offset,
        data_offset,
        index: fields.index,
        name,
        target,
        size: fields.size,
        inode: fields.inode,
        device: fields.device,
        mode: fields.mode,
        uid: fields.uid,
        gid: fields.gid,
        links: fields.links,
        modified: fields.modified,
        special: fields.special,
        sum: fields.sum,
    }))
}

/// Go forward `count` bytes, or fail with `cut` when they are not there.
pub(super) fn pass(
    input: &mut dyn TarInput,
    count: u64,
    cut: impl Fn() -> ArchiveError,
    step: &mut dyn FnMut(&dyn TarInput),
) -> Result<(), ArchiveError> {
    let mut left = count;
    while left > 0 {
        let piece = left.min(input.skip_step());
        if input.skip(piece)? != piece {
            return Err(cut());
        }
        left -= piece;
        if left > 0 {
            step(&*input);
        }
    }
    Ok(())
}

/// Whether only zeros follow, which pad an archive to the block of a tape.
fn zeros_to_end(
    input: &mut dyn TarInput,
    step: &mut dyn FnMut(&dyn TarInput),
) -> Result<bool, ArchiveError> {
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let count = match input.read(&mut buffer) {
            Ok(0) => return Ok(true),
            Ok(count) => count,
            // The decoder's own failure is reported at its end.
            Err(ArchiveError::InvalidArchive(_)) => return Ok(true),
            Err(error) => return Err(error),
        };
        if buffer[..count].iter().any(|&byte| byte != 0) {
            return Ok(false);
        }
        step(&*input);
    }
}

impl Member {
    fn kind(&self) -> Kind {
        if data_of_input(self.mode, self.size) {
            Kind::File
        } else {
            Kind::of_mode(self.mode)
        }
    }

    /// Whether the archive's own top folder: `.`, which names no output.
    fn is_root(&self) -> bool {
        matches!(part::trim_current(&self.name), b"" | b"." | b"/")
            && self.kind() == Kind::Directory
    }
}

/// The members as entries whose data is in `part`.
///
/// `attested` says that a check of the stream around the archive covered
/// the headers, and passed.
pub(super) fn items(
    members: &[Member],
    part: usize,
    folder: &Arc<str>,
    attested: bool,
) -> Vec<Item> {
    // Of several hard links, the SVR4 layouts store the data once, with the
    // last one; the others have a size of zero.
    let mut holders: HashMap<(u64, (u32, u32)), usize> = HashMap::new();
    let mut items: Vec<Item> = Vec::new();
    let mut linked = Vec::new();
    for member in members {
        if member.is_root() {
            continue;
        }
        let kind = member.kind();
        let mut item =
            Item::new(part::trim_current(&member.name).to_vec(), kind.clone()).inside(folder);
        item.attested = attested;
        item.mode = Some(member.mode & 0o7777);
        item.modified = Some(member.modified as i64);
        item.owner = Owner::id(member.uid);
        item.group = Owner::id(member.gid);
        item.offset = member.header_offset;
        item.facts
            .push(("Header", member.layout.label().to_owned()));
        match kind {
            Kind::File => {
                item.size = member.size;
                item.body = Body::Range {
                    part,
                    offset: member.data_offset,
                };
                let shared =
                    matches!(member.layout, Layout::Newc | Layout::Crc) && member.links > 1;
                if member.links > 1 {
                    item.facts.push(("Hard links", member.links.to_string()));
                }
                if shared {
                    let key = (member.inode, member.device);
                    if member.size > 0 {
                        holders.insert(key, items.len());
                    } else {
                        linked.push((items.len(), key));
                    }
                }
                // An empty link of a set has the sum of the data the last
                // one holds, or none, so only a member with data is checked.
                if member.layout == Layout::Crc && (member.size > 0 || !shared) {
                    item.check = Some(Check::Sum(member.sum));
                }
            }
            Kind::Symlink => item.target.clone_from(&member.target),
            Kind::CharDevice | Kind::BlockDevice => item.device = Some(member.special),
            // Nothing stored has the sum of nothing.
            Kind::Directory if member.layout == Layout::Crc && member.size == 0 => {
                item.check = Some(Check::Sum(member.sum));
            }
            _ => {}
        }
        items.push(item);
    }
    for (item, key) in linked {
        if let Some(&holder) = holders.get(&key) {
            items[item].shares = Some(holder);
            items[item].body = Body::None;
        }
    }
    items
}

/// What a pass over a part's content ended with: note damage, data after
/// the end, and whether a check covers the content.
pub(super) fn finish_part(
    opening: &Opening<'_>,
    contents: &mut Contents,
    part: &mut Part,
    input: &mut PartInput,
    what: &str,
    listed: bool,
) -> Result<(), ArchiveError> {
    use super::super::stream::StreamFailure;
    let PartInput::Decoded(input) = input else {
        return Ok(());
    };
    let finished = input.finish(&opening.file)?;
    let mut covered = match finished.decoded {
        Ok(decoded) => {
            if decoded.trailing.is_some() {
                contents.warnings.push(format!(
                    "Data that is not part of the compressed {what} follows it."
                ));
                contents.unlisted.get_or_insert_with(|| {
                    format!("data that is no part of the {what} follows it")
                });
            }
            decoded.checked
        }
        Err(
            failure @ (StreamFailure::Truncated
            | StreamFailure::CheckMismatch { .. }
            | StreamFailure::Damaged { .. }),
        ) if listed => {
            contents.doubt |= failure.leaves_doubt();
            // The listing may have met the same failure already.
            if contents.damage.is_none() {
                contents.damaged(format!("the {what} is damaged: {failure}"));
            }
            false
        }
        Err(failure) => return Err(failure.into()),
    };
    if !finished.digests.is_empty() {
        covered = finished.digests.iter().all(|d| d.matches);
        for d in finished.digests {
            let label = d.labels;
            if d.matches {
                contents.fact(d.field, format!("{label}, matches"));
            } else {
                contents.fact(d.field, format!("{label}, does not match"));
                contents.doubt = true;
                contents.damaged(format!("the {what} does not match its {label} digest"));
            }
        }
    }
    part.covered = covered;
    Ok(())
}

/// Open a CPIO archive, raw or in a compressed stream.
pub(super) fn open(opening: &Opening<'_>) -> Result<Contents, ArchiveError> {
    let whole = Window {
        start: 0,
        length: opening.length,
    };
    let outer = if looks_like_header(&opening.head) {
        None
    } else {
        Some(
            StreamFormat::detect(&opening.name, &opening.head)
                .ok_or_else(|| ArchiveError::InvalidArchive("not a CPIO archive".into()))?,
        )
    };
    let mut part = Part::encoded(whole, outer.map(Layer::Stream).into_iter().collect());
    let mut input = opening.open(&part)?;
    let listing = list(opening, input.input(), outer.is_some(), None)?;
    let mut contents = Contents::default();
    let layouts = layouts(&listing.members);
    contents.fact("CPIO layout", layouts);
    contents.fact(
        "Compression",
        outer.map_or("None", StreamFormat::label).to_owned(),
    );
    note_end(&mut contents, &listing, "archive");
    part.end = listing.end;
    finish_part(
        opening,
        &mut contents,
        &mut part,
        &mut input,
        "archive",
        !listing.members.is_empty(),
    )?;
    let sums = listing
        .members
        .iter()
        .any(|member| member.layout == Layout::Crc);
    if sums {
        contents
            .checks
            .push("Each file with data is compared with the sum its header records.".into());
    }
    match outer {
        Some(outer) if part.covered => contents.checks.push(format!(
            "A test reads the {} stream to its end and compares its check.",
            outer.label()
        )),
        _ if !sums => contents
            .checks
            .push("This CPIO records no check of its members' data.".into()),
        _ => {}
    }
    let items = items(&listing.members, 0, &"".into(), part.covered);
    contents.parts.push(part);
    contents.sections.push(Section::Items(items));
    Ok(contents)
}

/// The layouts the members use, which is one unless archives were joined.
pub(super) fn layouts(members: &[Member]) -> String {
    let mut names: Vec<&str> = Vec::new();
    for member in members {
        let name = member.layout.label();
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names.join(", ")
}

/// Note how a listing ended.
pub(super) fn note_end(contents: &mut Contents, listing: &Listing, what: &str) {
    if let Some(reason) = &listing.damage {
        contents.damaged(format!(
            "the {what} is damaged after {} members: {reason}",
            listing.members.len()
        ));
    } else if listing.trailing {
        contents.warnings.push(format!(
            "Data that is not part of the {what} follows its end."
        ));
        contents
            .unlisted
            .get_or_insert_with(|| format!("data that is no part of the {what} follows its end"));
    }
}
