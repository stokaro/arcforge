//! CPIO: the SVR4 (`newc`) layout and the same with sums (`crc`), the
//! portable ASCII layout (`odc`), the old binary layout in both byte orders,
//! and the headers RPM writes without names.
//!
//! From cpio(5) of FreeBSD and libarchive, and the RPM payload reader's
//! description of its stripped headers (docs/packages.md lists them).
//!
//! A file can hold several archives, as the images that start Linux do: some
//! that are not compressed, then one that is, with zeros between them. All of
//! them are listed, as Linux unpacks all of them (#1117).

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
    /// Which of the archives in the part it is in.
    archive: u32,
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
    /// The offset after the last trailer.
    pub end: u64,
    /// Where bytes other than zeros follow it that are no member.
    pub trailing: Option<u64>,
}

/// The size of the file with this number, for headers without names: an
/// RPM's payload leaves it to the package header.
pub(super) type Sizes<'a> = &'a dyn Fn(u32) -> Option<u64>;

/// Read every member of the archive `input` holds, and those of the archives
/// that follow it when `all` is set. Damage after the first member ends the
/// listing with the members before it.
pub(super) fn list(
    opening: &Opening<'_>,
    input: &mut dyn TarInput,
    decoded: bool,
    sizes: Option<Sizes<'_>>,
    all: bool,
) -> Result<Listing, ArchiveError> {
    let mut listing = Listing::default();
    let mut archive = 0;
    let input = &mut Returned::new(input);
    loop {
        match next(opening, input, sizes, &mut |input| {
            opening.report(input, decoded)
        }) {
            Ok(Some(member)) => {
                opening.member()?;
                listing.members.push(Member { archive, ..member });
            }
            Ok(None) => {
                listing.end = input.position();
                if input.skip_zeros(&mut |input| opening.report(input, decoded))? {
                    break;
                }
                if all && looks_like_header(input.peek(HEAD)?) {
                    archive += 1;
                    continue;
                }
                listing.trailing = Some(input.position());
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
        archive: 0,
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

/// How much of a file says what it is.
const HEAD: usize = 512;

/// An input that takes back what was read too far.
struct Returned<'a> {
    input: &'a mut dyn TarInput,
    bytes: Vec<u8>,
    at: usize,
}

impl<'a> Returned<'a> {
    fn new(input: &'a mut dyn TarInput) -> Self {
        Self {
            input,
            bytes: Vec::new(),
            at: 0,
        }
    }

    /// Pass the zeros that pad an archive to the block of a tape, or to where
    /// the next archive starts. Whether nothing else follows.
    fn skip_zeros(&mut self, step: &mut dyn FnMut(&dyn TarInput)) -> Result<bool, ArchiveError> {
        loop {
            if let Some(other) = self.bytes[self.at..].iter().position(|&byte| byte != 0) {
                self.at += other;
                return Ok(false);
            }
            self.at = 0;
            self.bytes.resize(64 * 1024, 0);
            let count = match self.input.read(&mut self.bytes) {
                Ok(count) => count,
                // The decoder's own failure is reported at its end.
                Err(ArchiveError::InvalidArchive(_)) => 0,
                Err(error) => return Err(error),
            };
            self.bytes.truncate(count);
            if count == 0 {
                return Ok(true);
            }
            step(&*self.input);
        }
    }

    /// The next `length` bytes, or what there is of them.
    fn peek(&mut self, length: usize) -> Result<&[u8], ArchiveError> {
        self.bytes.drain(..self.at);
        self.at = 0;
        let held = self.bytes.len();
        if held < length {
            self.bytes.resize(length, 0);
            let count = match self.input.read_full(&mut self.bytes[held..]) {
                Ok(count) => count,
                Err(ArchiveError::InvalidArchive(_)) => 0,
                Err(error) => {
                    self.bytes.truncate(held);
                    return Err(error);
                }
            };
            self.bytes.truncate(held + count);
        }
        Ok(&self.bytes[..length.min(self.bytes.len())])
    }
}

impl TarInput for Returned<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        let held = &self.bytes[self.at..];
        if held.is_empty() {
            return self.input.read(buffer);
        }
        let count = held.len().min(buffer.len());
        buffer[..count].copy_from_slice(&held[..count]);
        self.at += count;
        Ok(count)
    }

    fn skip(&mut self, count: u64) -> Result<u64, ArchiveError> {
        let held = ((self.bytes.len() - self.at) as u64).min(count);
        self.at += held as usize;
        Ok(held + self.input.skip(count - held)?)
    }

    fn position(&self) -> u64 {
        self.input.position() - (self.bytes.len() - self.at) as u64
    }

    fn source_position(&self) -> u64 {
        self.input.source_position()
    }

    fn check(&self) -> Result<(), ArchiveError> {
        self.input.check()
    }

    fn skip_step(&self) -> u64 {
        self.input.skip_step()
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
    // last one; the others have a size of zero. Another archive has numbers of
    // its own.
    let mut holders: HashMap<(u32, u64, (u32, u32)), usize> = HashMap::new();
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
                    let key = (member.archive, member.inode, member.device);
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
    if finish_stream(opening, contents, part, input, what, listed)?.is_some() {
        contents.warnings.push(format!(
            "Data that is not part of the compressed {what} follows it."
        ));
        contents
            .unlisted
            .get_or_insert_with(|| format!("data that is no part of the {what} follows it"));
    }
    Ok(())
}

/// [`finish_part`], where data after the stream can be more to list. Its offset
/// in the part's window is returned.
fn finish_stream(
    opening: &Opening<'_>,
    contents: &mut Contents,
    part: &mut Part,
    input: &mut PartInput,
    what: &str,
    listed: bool,
) -> Result<Option<u64>, ArchiveError> {
    use super::super::stream::StreamFailure;
    let PartInput::Decoded(input) = input else {
        return Ok(None);
    };
    let finished = input.finish(&opening.file)?;
    let mut trailing = None;
    let mut covered = match finished.decoded {
        Ok(decoded) => {
            trailing = decoded.trailing;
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
    Ok(trailing)
}

/// Open the CPIO archives of a file: raw, in a compressed stream, or several of
/// both, one after the other.
pub(super) fn open(opening: &Opening<'_>) -> Result<Contents, ArchiveError> {
    let mut contents = Contents::default();
    let mut found = Found::default();
    let mut start = 0;
    let mut head = opening.head.clone();
    while let Some(end) = segment(opening, &mut contents, &mut found, start, &head)? {
        let Some(next) = after_zeros(opening, end)? else {
            break;
        };
        (start, head) = next;
    }
    contents.fact("CPIO layout", found.layouts.join(", "));
    contents.fact("Compression", found.streams.join(", "));
    // An image that starts Linux has an `init`. Any other CPIO can be of a folder.
    contents.from_top = found.init;
    below_links(opening, &mut contents)?;
    if found.archives > 1 {
        contents.fact(
            "Archives",
            format!("{}, one after the other", found.archives),
        );
    }
    if found.sums {
        contents
            .checks
            .push("Each file with data is compared with the sum its header records.".into());
    }
    for stream in &found.checked {
        contents.checks.push(format!(
            "A test reads the {stream} stream to its end and compares its check."
        ));
    }
    if !found.sums && (found.checked.is_empty() || found.unchecked) {
        contents.checks.push(if found.checked.is_empty() {
            "This CPIO records no check of its members' data.".into()
        } else {
            "The archives that are not in such a stream record no check of their members' data."
                .into()
        });
    }
    Ok(contents)
}

/// How many links of a path are followed, as in Linux.
const MAX_LINKS: usize = 40;
/// The longest path in Linux, here with all links that are followed.
const MAX_PATH: usize = 4096;

/// Give a member below a symbolic link of the archive the path that the link leads
/// to. Linux writes it there: with `lib` a link to `usr/lib`, `lib/a` is
/// `usr/lib/a`. An extraction writes nothing through a link, so the list has the
/// path. It never leads out of the archive: a member whose path would, or has too
/// many links, keeps its own.
fn below_links(opening: &Opening<'_>, contents: &mut Contents) -> Result<(), ArchiveError> {
    let from_top = contents.from_top;
    let mut lists: Vec<&mut Vec<Item>> = (contents.sections.iter_mut())
        .filter_map(|section| match section {
            Section::Items(items) => Some(items),
            Section::Tar { .. } => None,
        })
        .collect();
    let mut links = Links::default();
    for item in lists.iter().flat_map(|items| items.iter()) {
        if item.kind == Kind::Symlink && usable(item) {
            opening.work(MAX_PATH as u64)?;
            opening.charge(links.expect(&item.name) + item.target.len() as u64)?;
        }
    }
    if links.places.len() == 1 {
        return Ok(());
    }
    for item in lists.iter_mut().flat_map(|items| items.iter_mut()) {
        if !usable(item) {
            continue;
        }
        opening.work(MAX_PATH as u64)?;
        if let Some(path) = links.resolve(&item.name, from_top) {
            opening.charge(path.len() as u64)?;
            let stored = String::from_utf8_lossy(&item.name).into_owned();
            item.facts.push(("Stored as", stored));
            item.name = path;
            if item.kind == Kind::Symlink {
                opening.charge(links.expect(&item.name))?;
            }
        }
        links.pass(
            &item.name,
            (item.kind == Kind::Symlink).then_some(&item.target),
        );
    }
    Ok(())
}

/// Linux does not take a longer path either.
fn usable(item: &Item) -> bool {
    item.name.len() <= MAX_PATH && item.target.len() <= MAX_PATH
}

/// The paths at which a file has a link, and what is there after the members so
/// far. A path without a link needs no place.
struct Links {
    /// The first one is the top.
    places: Vec<Place>,
}

#[derive(Default)]
struct Place {
    children: HashMap<Vec<u8>, usize>,
    target: Option<Vec<u8>>,
    /// It is a folder with something in it, which no link replaces.
    holds: bool,
}

impl Default for Links {
    fn default() -> Self {
        Self {
            places: vec![Place::default()],
        }
    }
}

fn parts(path: &[u8]) -> impl DoubleEndedIterator<Item = &[u8]> {
    path.split(|&byte| byte == b'/')
        .filter(|part| !matches!(*part, b"" | b"."))
}

impl Links {
    /// Make the places of a link's path, and return about the memory they take.
    fn expect(&mut self, name: &[u8]) -> u64 {
        let mut at = 0;
        let mut taken = 0;
        for part in parts(name) {
            let next = self.places.len();
            at = match self.places[at].children.get(part) {
                Some(&known) => known,
                None => {
                    self.places[at].children.insert(part.to_vec(), next);
                    self.places.push(Place::default());
                    taken += (2 * size_of::<Place>() + part.len()) as u64;
                    next
                }
            };
        }
        taken
    }

    fn below(&self, at: Option<usize>, part: &[u8]) -> Option<usize> {
        self.places[at?].children.get(part).copied()
    }

    /// A member called `name` is there now, a link when it has a target.
    fn pass(&mut self, name: &[u8], target: Option<&Vec<u8>>) {
        let mut at = 0;
        for part in parts(name) {
            self.places[at].holds = true;
            match self.below(Some(at), part) {
                Some(next) => at = next,
                None => return,
            }
        }
        let place = &mut self.places[at];
        place.target = target.filter(|_| !place.holds).cloned();
    }

    /// The path of a member called `name` when a folder of it is a link.
    fn resolve(&self, name: &[u8], from_top: bool) -> Option<Vec<u8>> {
        let mut left: Vec<&[u8]> = parts(name).rev().collect();
        // The path so far, with the place of each part.
        let mut path: Vec<(&[u8], Option<usize>)> = Vec::new();
        let (mut followed, mut length) = (0, 0);
        while let Some(part) = left.pop() {
            length += part.len() + 1;
            if length > MAX_PATH {
                return None;
            }
            if part == b".." {
                // What is above the top of a file system is the top.
                if path.pop().is_none() && !from_top {
                    return None;
                }
                continue;
            }
            let folder = path.last().map_or(Some(0), |(_, at)| *at);
            let place = self.below(folder, part);
            path.push((part, place));
            if left.is_empty() {
                break;
            }
            let Some(target) = place.and_then(|at| self.places[at].target.as_deref()) else {
                continue;
            };
            followed += 1;
            let absolute = target.starts_with(b"/");
            if followed > MAX_LINKS || absolute && !from_top {
                return None;
            }
            if absolute {
                path.clear();
            } else {
                path.pop();
            }
            left.extend(parts(target).rev());
        }
        let path: Vec<&[u8]> = path.into_iter().map(|(part, _)| part).collect();
        (followed > 0 && !path.is_empty()).then(|| path.join(&b'/'))
    }
}

/// What the archives of a file have, each thing once.
#[derive(Default)]
struct Found {
    archives: u64,
    layouts: Vec<&'static str>,
    streams: Vec<&'static str>,
    checked: Vec<&'static str>,
    unchecked: bool,
    sums: bool,
    /// There is an `init`, which Linux starts.
    init: bool,
}

fn once(names: &mut Vec<&'static str>, name: &'static str) {
    if !names.contains(&name) {
        names.push(name);
    }
}

/// List the archives from `start`, where the file has `head`, to the end of
/// their stream, or to where another stream starts. The offset after them is
/// returned when there can be more.
fn segment(
    opening: &Opening<'_>,
    contents: &mut Contents,
    found: &mut Found,
    start: u64,
    head: &[u8],
) -> Result<Option<u64>, ArchiveError> {
    let first = found.archives == 0;
    let outer = if looks_like_header(head) {
        None
    } else if first {
        let outer = StreamFormat::detect(&opening.name, head);
        Some(outer.ok_or_else(|| ArchiveError::InvalidArchive("not a CPIO archive".into()))?)
    } else {
        // Linux knows `.lzma` data, which has no signature, by these two bytes.
        let lzma = head.starts_with(&[0x5d, 0]);
        let name = if lzma { "next.lzma" } else { "" };
        match StreamFormat::detect(name, head) {
            Some(outer) if starts_cpio(opening, start, outer)? => Some(outer),
            _ => {
                note_trailing(contents, "archive");
                return Ok(None);
            }
        }
    };
    let window = Window {
        start,
        length: opening.length - start,
    };
    let mut part = Part::encoded(window, outer.map(Layer::Stream).into_iter().collect());
    // Each part and what is noted of it is kept.
    opening.charge(size_of::<Part>() as u64)?;
    let mut input = opening.open(&part)?;
    let listing = match list(opening, input.input(), outer.is_some(), None, true) {
        Ok(listing) => listing,
        Err(ArchiveError::InvalidArchive(reason)) if !first => {
            // Its start was one of an archive, so files are missing.
            contents.damaged(format!(
                "what follows archive {} in the file is not read: {reason}",
                found.archives
            ));
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    found.archives += 1 + (listing.members.last()).map_or(0, |member| u64::from(member.archive));
    once(&mut found.streams, outer.map_or("None", StreamFormat::name));
    for member in &listing.members {
        once(&mut found.layouts, member.layout.label());
        found.sums |= member.layout == Layout::Crc;
        found.init |= part::trim_current(&member.name) == b"init";
    }
    part.end = listing.end;
    let mut next = None;
    if listing.damage.is_some() || outer.is_some() {
        note_end(contents, &listing, "archive");
    } else {
        next = listing.trailing.map(|offset| start + offset);
    }
    let after = finish_stream(
        opening,
        contents,
        &mut part,
        &mut input,
        "archive",
        !listing.members.is_empty(),
    )?;
    if let Some(after) = after {
        next = Some(start + after);
    }
    if let Some(next) = next {
        part.window.length = next - start;
    }
    match outer {
        Some(outer) if part.covered => once(&mut found.checked, outer.name()),
        _ => found.unchecked = true,
    }
    let items = items(
        &listing.members,
        contents.parts.len(),
        &"".into(),
        part.covered,
    );
    contents.parts.push(part);
    contents.sections.push(Section::Items(items));
    Ok(next.filter(|_| listing.damage.is_none()))
}

/// Whether a stream of `format` at `start` begins with a CPIO. Other data can look
/// like one of its headers.
fn starts_cpio(
    opening: &Opening<'_>,
    start: u64,
    format: StreamFormat,
) -> Result<bool, ArchiveError> {
    let window = Window {
        start,
        length: opening.length - start,
    };
    let mut input = opening.open(&Part::encoded(window, vec![Layer::Stream(format)]))?;
    let mut head = [0; HEAD];
    let mut held = 0;
    while held < head.len() {
        match input.input().read(&mut head[held..]) {
            Ok(0) | Err(ArchiveError::InvalidArchive(_) | ArchiveError::Unsupported(_)) => break,
            Ok(count) => held += count,
            Err(error) => return Err(error),
        }
    }
    Ok(looks_like_header(&head[..held]))
}

/// The first byte that is no zero from `at` on, with the bytes there. `None` at
/// the end of the file.
fn after_zeros(opening: &Opening<'_>, at: u64) -> Result<Option<(u64, Vec<u8>)>, ArchiveError> {
    let rest = Part::stored(Window {
        start: at,
        length: opening.length.saturating_sub(at),
    });
    let mut input = opening.open(&rest)?;
    let mut input = Returned::new(input.input());
    if input.skip_zeros(&mut |input| opening.report(input, false))? {
        return Ok(None);
    }
    let head = input.peek(HEAD)?.to_vec();
    Ok(Some((at + input.position(), head)))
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
    } else if listing.trailing.is_some() {
        note_trailing(contents, what);
    }
}

fn note_trailing(contents: &mut Contents, what: &str) {
    contents.warnings.push(format!(
        "Data that is not part of the {what} follows its end."
    ));
    contents
        .unlisted
        .get_or_insert_with(|| format!("data that is no part of the {what} follows its end"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_below_links_stays_in_the_archive() {
        let mut links = Links::default();
        let there = [
            ("lib", "/usr/lib"),
            ("usr/lib64", "lib"),
            ("sub/up", "../usr"),
            ("chain", "sub/up/lib64"),
            ("out", "../../etc"),
            ("a", "b"),
            ("b", "a"),
            ("self", "self/self"),
        ];
        for (name, _) in there.into_iter().chain([("usr", "")]) {
            links.expect(name.as_bytes());
        }
        for (name, target) in there {
            links.pass(name.as_bytes(), Some(&target.as_bytes().to_vec()));
        }
        let resolve = |name: &str, from_top| {
            let path = links.resolve(name.as_bytes(), from_top);
            path.map(|path| String::from_utf8(path).unwrap())
        };
        for (name, from_top, relative) in [
            ("lib/new", Some("usr/lib/new"), None),
            ("./lib//x/new", Some("usr/lib/x/new"), None),
            ("sub/up/new", Some("usr/new"), Some("usr/new")),
            ("chain/new", Some("usr/lib/new"), Some("usr/lib/new")),
            // The top of a file system is above itself.
            ("out/new", Some("etc/new"), None),
            // The link itself, and a path without one.
            ("lib", None, None),
            ("usr/bin/new", None, None),
            ("a/new", None, None),
            ("self/new", None, None),
        ] {
            assert_eq!(resolve(name, true).as_deref(), from_top, "{name}");
            assert_eq!(resolve(name, false).as_deref(), relative, "{name}");
        }
        let long = [b"sub/up/".to_vec(), b"x/".repeat(2100)].concat();
        assert_eq!(links.resolve(&long, true), None);
        // A folder takes the place of a link, and a link not that of a folder with
        // something in it.
        links.pass(b"lib", None);
        links.pass(b"usr", Some(&b"other".to_vec()));
        assert_eq!(links.resolve(b"lib/new", true), None);
        assert_eq!(links.resolve(b"usr/lib/new", true), None);
    }
}
