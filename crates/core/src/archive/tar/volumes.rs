//! The volumes of one TAR archive, as `tar --multi-volume` writes them (#1113).
//!
//! GNU tar cuts an archive at any block. A volume that starts inside the data of
//! a file has a header that names it: a GNU `M` header, or a PAX global header with
//! `GNU.volume` records before a member named `GNUFileParts`. It says how much of
//! the file is in the volumes before, and how much is left. One that starts
//! between two members, or inside the records of a long name, has such a header
//! only for the next file, whose own header follows, or none. A label with the
//! number of the volume can come first. Without these headers, the volumes joined
//! in order are the archive.
//!
//! No volume says how the others are called. They are looked for beside the
//! selected one by the number in its name, through the sidecar resolver, and a
//! file belongs to the set only when it goes on where the archive ended.
//!
//! On macOS a look beside the selected file can ask the user for access to the
//! folder, so there is none for an archive that starts and ends by itself.

use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use super::super::ArchiveError;
use super::super::source::{
    FileKey, JoinedSource, PartSource, Parts, ReadSource, SidecarKind, SidecarPolicy,
    SidecarReference, SidecarResolver, TraversalBudget, os_string_from_bytes,
};
use super::header::{
    BLOCK, BLOCK_BYTES, Block, HeaderFormat, bytes, checksum_matches, field, is_zero, padded, text,
    unsigned,
};

/// The most bytes of PAX records or of a long name that are read.
const MAX_RECORDS: u64 = 1 << 20;
/// What GNU tar writes at once, when nothing else is asked for. Its archives
/// have a multiple of it.
const RECORD: u64 = 20 * BLOCK;

fn invalid(message: impl Into<String>) -> ArchiveError {
    ArchiveError::InvalidArchive(message.into())
}

/// The block at `at`, or `None` where the source ends before its end.
fn block(source: &dyn ReadSource, at: u64) -> Result<Option<Block>, ArchiveError> {
    let mut block = [0; BLOCK_BYTES];
    let mut filled = 0;
    while filled < BLOCK_BYTES {
        match source.read_at(at + filled as u64, &mut block[filled..])? {
            0 => return Ok(None),
            count => filled += count,
        }
    }
    Ok(Some(block))
}

/// What a block of an archive is where a header is expected.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Found {
    Header,
    Zeros,
    /// Data, or the end of the file.
    Other,
}

impl Found {
    fn at(source: &dyn ReadSource, at: u64) -> Result<Self, ArchiveError> {
        Ok(match block(source, at)? {
            Some(block) if is_zero(&block) => Self::Zeros,
            Some(block) if checksum_matches(&block) => Self::Header,
            _ => Self::Other,
        })
    }
}

/// The value of the PAX record `key` in `records`.
fn record<'a>(records: &'a [u8], key: &str) -> Option<&'a [u8]> {
    let mut rest = records;
    while let Some(space) = rest.iter().position(|&byte| byte == b' ') {
        let length: usize = std::str::from_utf8(&rest[..space]).ok()?.parse().ok()?;
        let line = rest.get(space + 1..length)?.strip_suffix(b"\n")?;
        if let Some(value) = line
            .strip_prefix(key.as_bytes())
            .and_then(|value| value.strip_prefix(b"="))
        {
            return Some(value);
        }
        rest = &rest[length..];
    }
    None
}

fn decimal(value: Option<&[u8]>) -> Option<u64> {
    std::str::from_utf8(value?).ok()?.parse().ok()
}

/// The size that `header` gives its data.
fn size_of(header: &Block) -> Result<u64, ArchiveError> {
    unsigned(bytes(header, field::SIZE))
        .map(Option::unwrap_or_default)
        .map_err(|_| invalid("a TAR header has no valid size"))
}

/// The `size` bytes behind the header at `at`, which are records or a name.
fn records(source: &dyn ReadSource, at: u64, size: u64) -> Result<Vec<u8>, ArchiveError> {
    let mut data = Vec::new();
    let mut from = at + BLOCK;
    while (data.len() as u64) < size.min(MAX_RECORDS) {
        let Some(part) = block(source, from)? else {
            break;
        };
        data.extend_from_slice(&part);
        from += BLOCK;
    }
    data.truncate(size.min(MAX_RECORDS) as usize);
    Ok(data)
}

/// Where the data of the header at `at` ends, with its padding.
fn after(at: u64, size: u64) -> Result<u64, ArchiveError> {
    padded(size)
        .and_then(|size| at.checked_add(BLOCK)?.checked_add(size))
        .ok_or_else(|| invalid("a member is too large"))
}

/// The label of a volume, `Backup Volume 2`.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Label {
    text: Vec<u8>,
    number: u64,
}

impl Label {
    fn parse(label: &[u8]) -> Option<Self> {
        const NUMBER: &[u8] = b" Volume ";
        let at = label
            .windows(NUMBER.len())
            .rposition(|part| part == NUMBER)?;
        Some(Self {
            text: label[..at].to_vec(),
            number: decimal(Some(&label[at + NUMBER.len()..]))?,
        })
    }

    fn is_before(&self, next: &Self) -> bool {
        self.text == next.text && self.number.checked_add(1) == Some(next.number)
    }
}

/// Whether `label` is that of a later volume. An archive of its own can have such
/// a name as well.
pub(super) fn is_later_label(label: &str) -> bool {
    Label::parse(label.as_bytes()).is_some_and(|label| label.number > 1)
}

/// Whether `source` starts with such a label.
pub(in crate::archive) fn has_later_label(source: &dyn ReadSource) -> Result<bool, ArchiveError> {
    let label = Head::read(source)?.label;
    Ok(label.is_some_and(|label| label.number > 1))
}

/// The file that the header at the start of a volume names.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Rest {
    name: Vec<u8>,
    /// A GNU header has room for 100 bytes of a name.
    cut_name: bool,
    /// How much of the file is in the volumes before, holes included.
    offset: u64,
    /// How many of its stored bytes are left.
    left: u64,
}

impl Rest {
    fn names(&self, member: &[u8]) -> bool {
        self.name == member || (self.cut_name && member.starts_with(&self.name))
    }

    /// Whether the rest of `member` is meant, of which `left` bytes are open.
    fn continues(&self, member: &Member, left: u64) -> bool {
        self.names(&member.name)
            && self.left == left
            && self.offset.checked_add(left) == Some(member.size)
    }

    /// Whether `member` is meant, which has its own header behind the one that
    /// names it. GNU tar writes ahead, so folders and links can come first, and
    /// the map of a sparse file can count as written.
    fn announces(&self, member: &Member) -> bool {
        self.names(&member.name)
            && self.left <= member.stored
            && self.offset.checked_add(self.left) == Some(member.size)
    }
}

/// How a volume starts.
#[derive(Clone, Debug)]
struct Head {
    /// The first block.
    first: Found,
    /// Where the archive goes on, behind the headers that only the volume has.
    data_at: u64,
    label: Option<Label>,
    rest: Option<Rest>,
}

impl Head {
    /// Whether the volume says that it is not the first one.
    fn is_later(&self) -> bool {
        self.rest.is_some() || self.label.as_ref().is_some_and(|label| label.number > 1)
    }

    fn read(source: &dyn ReadSource) -> Result<Self, ArchiveError> {
        let mut head = Self {
            first: Found::at(source, 0)?,
            data_at: 0,
            label: None,
            rest: None,
        };
        if head.first != Found::Header {
            return Ok(head);
        }
        if let Some(label) = block(source, 0)?.filter(|block| block[field::TYPEFLAG] == b'V') {
            head.label = Label::parse(text(&label, field::NAME));
            if head.label.is_none() {
                return Ok(head);
            }
            head.data_at = BLOCK;
        }
        let at = head.data_at;
        let Some(header) = block(source, at)?.filter(checksum_matches) else {
            return Ok(head);
        };
        let Ok(size) = size_of(&header) else {
            return Ok(head);
        };
        match header[field::TYPEFLAG] {
            b'M' => {
                let name = text(&header, field::NAME);
                head.rest = Some(Rest {
                    name: name.to_vec(),
                    cut_name: name.len() == field::NAME.1,
                    offset: unsigned(bytes(&header, field::GNU_OFFSET))
                        .ok()
                        .flatten()
                        .unwrap_or(0),
                    left: size,
                });
                head.data_at = at + BLOCK;
            }
            b'g' => {
                let Ok(behind) = after(at, size) else {
                    return Ok(head);
                };
                let records = records(source, at, size)?;
                if let Some(label) = record(&records, "GNU.volume.label").and_then(Label::parse) {
                    head.label = Some(label);
                    head.data_at = behind;
                }
                if let Some(name) = record(&records, "GNU.volume.filename")
                    && let Some(data_at) = behind_part(source, behind)?
                {
                    let number = |key| decimal(record(&records, key)).unwrap_or(0);
                    head.rest = Some(Rest {
                        name: name.to_vec(),
                        cut_name: false,
                        offset: number("GNU.volume.offset"),
                        left: number("GNU.volume.size"),
                    });
                    head.data_at = data_at;
                }
            }
            _ => {}
        }
        Ok(head)
    }
}

/// Where the data of the member at `at` starts, which PAX volumes have for the
/// rest of a file. Records of its own can come first.
fn behind_part(source: &dyn ReadSource, mut at: u64) -> Result<Option<u64>, ArchiveError> {
    for _ in 0..2 {
        let Some(header) = block(source, at)?.filter(checksum_matches) else {
            return Ok(None);
        };
        if header[field::TYPEFLAG] != b'x' {
            return Ok(Some(at + BLOCK));
        }
        let Ok(behind) = size_of(&header).and_then(|size| after(at, size)) else {
            return Ok(None);
        };
        at = behind;
    }
    Ok(None)
}

/// A member of the archive that has data.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Member {
    name: Vec<u8>,
    /// Its size with the holes of a sparse file.
    size: u64,
    stored: u64,
    /// Where its data ends, without the padding.
    end: u64,
    /// It is a file, and no folder, link or device.
    file: bool,
}

/// The name in `header` itself.
fn header_name(header: &Block) -> Vec<u8> {
    let name = text(header, field::NAME);
    match HeaderFormat::of(header) {
        HeaderFormat::Ustar if !text(header, field::PREFIX).is_empty() => {
            [text(header, field::PREFIX), b"/", name].concat()
        }
        _ => name.to_vec(),
    }
}

/// Follows the headers of an archive that is read volume by volume.
#[derive(Clone, Default)]
struct Walk {
    /// Where the next header is in the joined bytes. This is past their end when
    /// the data of a member goes on in the next volume.
    next: u64,
    /// Where what belongs to the header at `next` ends, when that is past the
    /// end of the joined bytes, and whether another header follows there.
    waits: Option<(u64, bool)>,
    /// What records say of the next member.
    name: Option<Vec<u8>>,
    stored: Option<u64>,
    size: Option<u64>,
    last: Option<Member>,
    /// The block before `next` is zeros.
    zeros: bool,
    ended: bool,
}

impl Walk {
    /// From the start of `volume` alone, whose `head` is read. `None` when only
    /// the volume before it says where its first header is.
    fn alone(volume: &dyn ReadSource, head: &Head) -> Result<Option<Self>, ArchiveError> {
        let mut walk = Self {
            next: head.data_at,
            ..Self::default()
        };
        let Some(rest) = &head.rest else {
            return Ok(Some(walk));
        };
        // Records of its own can be in the volume before, so only the start of
        // its name is sure.
        let is_named = |member: &Member| {
            let length = rest.name.len().min(member.name.len());
            length > 0 && rest.name[..length] == member.name[..length]
        };
        let own = walk.clone().next_file(volume);
        if !matches!(own, Ok(Some(member)) if is_named(&member)) {
            if rest.offset == 0 && Found::at(volume, head.data_at)? != Found::Header {
                return Ok(None);
            }
            walk.next = after(head.data_at, rest.left)? - BLOCK;
        }
        Ok(Some(walk))
    }

    /// Follow the headers to the end of the archive, or of `source`.
    fn go_on(
        &mut self,
        source: &dyn ReadSource,
        budget: &TraversalBudget,
    ) -> Result<(), ArchiveError> {
        while !self.ended && self.next < source.len() {
            budget.check()?;
            if !self.step(source)? {
                break;
            }
        }
        Ok(())
    }

    /// Go on to the next file, behind folders and links. `None` when `source`
    /// ends before it.
    fn next_file(&mut self, source: &dyn ReadSource) -> Result<Option<Member>, ArchiveError> {
        while !self.zeros && self.next < source.len() && self.step(source)? {
            if self.last.as_ref().is_some_and(|member| member.file) {
                return Ok(self.last.clone());
            }
        }
        Ok(None)
    }

    /// Read the header at `next`. `false` when what belongs to it goes on in the
    /// next volume.
    fn step(&mut self, source: &dyn ReadSource) -> Result<bool, ArchiveError> {
        let at = self.next;
        let Some(header) = block(source, at)? else {
            return Err(invalid("a volume ends inside a header"));
        };
        self.waits = None;
        self.last = None;
        if is_zero(&header) {
            self.next += BLOCK;
            // The second block of the end can be in the next volume.
            self.ended = self.zeros || self.next < source.len();
            self.zeros = true;
            return Ok(true);
        }
        if !checksum_matches(&header) {
            return Err(invalid("a volume does not go on with a TAR header"));
        }
        let typeflag = header[field::TYPEFLAG];
        let size = size_of(&header)?;
        if matches!(typeflag, b'x' | b'g' | b'L' | b'K') {
            let behind = after(at, size)?;
            if behind > source.len() {
                self.waits = Some((behind, true));
                return Ok(false);
            }
            if typeflag == b'L' {
                let mut name = records(source, at, size)?;
                name.truncate(
                    name.iter()
                        .position(|&byte| byte == 0)
                        .unwrap_or(name.len()),
                );
                self.name = Some(name);
            } else if typeflag == b'x' {
                let records = records(source, at, size)?;
                let find = |key| record(&records, key);
                if let Some(name) = find("GNU.sparse.name").or_else(|| find("path")) {
                    self.name = Some(name.to_vec());
                }
                self.stored = decimal(find("size")).or(self.stored);
                self.size = decimal(find("GNU.sparse.realsize"))
                    .or_else(|| decimal(find("GNU.sparse.size")))
                    .or(self.size);
            }
            self.next = behind;
            return Ok(true);
        }
        let mut data_at = at + BLOCK;
        // The map of a GNU sparse file goes on in more blocks.
        let mut more = typeflag == b'S' && header[field::GNU_IS_EXTENDED] != 0;
        while more {
            let Some(map) = block(source, data_at)? else {
                self.waits = Some((data_at + BLOCK, false));
                return Ok(false);
            };
            more = map[504] != 0;
            data_at += BLOCK;
        }
        let name = self.name.take().unwrap_or_else(|| header_name(&header));
        let mut stored = self.stored.take().unwrap_or(size);
        // Links, folders and devices have no data, and a label none.
        if matches!(typeflag, b'1'..=b'6' | b'V') && !(typeflag == b'1' && stored > 0) {
            stored = 0;
        }
        let holes = (typeflag == b'S')
            .then(|| unsigned(bytes(&header, field::GNU_REALSIZE)).ok().flatten())
            .flatten();
        self.next = after(data_at - BLOCK, stored)?;
        self.last = Some(Member {
            name,
            size: self.size.take().or(holes).unwrap_or(stored),
            stored,
            end: data_at + stored,
            file: matches!(typeflag, b'0' | 0 | b'7' | b'S'),
        });
        Ok(true)
    }

    /// Whether the archive goes on behind `end`, the end of the volume, without
    /// the data of a file: with a header, the records of one, or the end.
    fn runs_on(&self, end: u64) -> bool {
        !self.ended && (self.waits.is_some() || self.next == end)
    }
}

/// How sure it is that a volume follows another one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Joint {
    /// Its headers say so.
    Marked,
    /// It is a later volume of some set, and starts with a whole member. Only its
    /// name says that it is this set.
    Later,
    /// It starts with a whole member, and nothing says that it is a volume.
    ByName,
}

/// How the archive that `walk` followed to `end` goes on in a volume that starts
/// with `head`, or `None` when that is no volume behind it. `label` is that of the
/// volume before, and `joined` has the new volume at its end.
fn joint(
    walk: &Walk,
    end: u64,
    label: Option<&Label>,
    head: &Head,
    joined: &dyn ReadSource,
) -> Result<Option<Joint>, ArchiveError> {
    let in_order = match (label, &head.label) {
        (Some(label), Some(next)) => label.is_before(next),
        (label, next) => label.is_none() && next.is_none(),
    };
    if !in_order {
        return Ok(None);
    }
    if walk.waits.is_none() && walk.next > end {
        let fits = (walk.last.as_ref().zip(head.rest.as_ref())).is_some_and(|(member, rest)| {
            (member.end.checked_sub(end)).is_some_and(|left| rest.continues(member, left))
        });
        return Ok(fits.then_some(Joint::Marked));
    }
    let next = Found::at(joined, end)?;
    if walk.zeros {
        return Ok((next == Found::Zeros).then_some(Joint::Marked));
    }
    // The header that comes next has to be where the records before it end.
    let mut own = walk.clone();
    let file = match own.next_file(joined) {
        Ok(file) => file,
        Err(ArchiveError::InvalidArchive(_)) => return Ok(None),
        Err(error) => return Err(error),
    };
    let announced = head.rest.as_ref().zip(file);
    if announced.is_some_and(|(rest, file)| !rest.announces(&file)) {
        return Ok(None);
    }
    let marked = walk.waits.is_some() || next == Found::Zeros || head.label.is_some();
    Ok(Some(match &head.rest {
        _ if marked => Joint::Marked,
        Some(_) => Joint::Later,
        None => Joint::ByName,
    }))
}

/// The number in a file name that counts volumes: the last run of digits.
#[derive(Clone, Debug)]
struct Numbered {
    before: Vec<u8>,
    after: Vec<u8>,
    width: usize,
    number: u64,
}

impl Numbered {
    fn parse(name: &[u8]) -> Option<Self> {
        let end = name.iter().rposition(u8::is_ascii_digit)? + 1;
        let start = name[..end]
            .iter()
            .rposition(|byte| !byte.is_ascii_digit())
            .map_or(0, |last| last + 1);
        Some(Self {
            before: name[..start].to_vec(),
            after: name[end..].to_vec(),
            width: end - start,
            number: std::str::from_utf8(&name[start..end]).ok()?.parse().ok()?,
        })
    }

    fn name(&self, number: u64) -> OsString {
        let mut name = self.before.clone();
        name.extend_from_slice(format!("{number:0width$}", width = self.width).as_bytes());
        name.extend_from_slice(&self.after);
        os_string_from_bytes(name)
    }

    /// The names that the volume before this one can have. Before `x-10.tar`
    /// comes `x-9.tar`, or `x-09.tar`.
    fn before(&self) -> Vec<OsString> {
        let Some(number) = self.number.checked_sub(1) else {
            return Vec::new();
        };
        let padded = self.number.checked_ilog10().unwrap_or(0) as usize + 1 < self.width;
        let shorter = number.checked_ilog10().unwrap_or(0) as usize + 1 < self.width;
        let plain = (!padded && shorter).then(|| {
            Self {
                width: 1,
                ..self.clone()
            }
            .name(number)
        });
        let first = (self.number == 2).then(|| self.without_number()).flatten();
        plain
            .into_iter()
            .chain([self.name(number)])
            .chain(first)
            .collect()
    }

    /// The name of a first volume without a number: `x.tar` before `x.tar-2`,
    /// `x-2.tar` or `x.2.tar`.
    fn without_number(&self) -> Option<OsString> {
        let mut name = self.before.clone();
        if matches!(name.last(), Some(b'-' | b'.' | b'_' | b' ')) {
            name.pop();
        }
        name.extend_from_slice(&self.after);
        (!name.is_empty()).then(|| os_string_from_bytes(name))
    }

    fn following(self) -> Option<Self> {
        Some(Self {
            number: self.number.checked_add(1)?,
            ..self
        })
    }
}

/// The names that the second volume of `first`, a name without a number, can
/// have.
fn second_names(first: &[u8]) -> Vec<Numbered> {
    let dot = first
        .iter()
        .rposition(|&byte| byte == b'.')
        .unwrap_or(first.len());
    let (stem, extension) = first.split_at(dot);
    let mut names = Vec::new();
    for separator in [&b"-"[..], b".", b"_", b""] {
        names.push(([first, separator].concat(), Vec::new()));
        names.push(([stem, separator].concat(), extension.to_vec()));
    }
    // `x-12.tar` does not follow `x-1.tar`.
    names.retain(|(before, _)| !before.last().is_some_and(u8::is_ascii_digit));
    names
        .into_iter()
        .map(|(before, after)| Numbered {
            before,
            after,
            width: 1,
            number: 2,
        })
        .collect()
}

/// The names that the volume after `name`, the first one, can have.
fn next_names(name: &[u8]) -> Vec<Numbered> {
    let own = Numbered::parse(name).and_then(Numbered::following);
    own.into_iter().chain(second_names(name)).collect()
}

struct Finder<'a> {
    parts: Arc<Parts>,
    chain: Vec<FileKey>,
    budget: &'a TraversalBudget,
}

impl<'a> Finder<'a> {
    fn new(
        selected: &Path,
        sidecars: Option<&SidecarPolicy>,
        budget: &'a TraversalBudget,
    ) -> Result<Self, ArchiveError> {
        let policy = sidecars
            .cloned()
            .unwrap_or_else(|| SidecarPolicy::siblings_of(selected));
        let parts = Parts::new(
            Arc::new(SidecarResolver::new(policy)),
            Arc::new(AtomicU64::new(0)),
            budget,
        );
        Ok(Self {
            parts,
            chain: Vec::new(),
            budget,
        })
    }

    fn select(&mut self, selected: &Path) -> Result<(), ArchiveError> {
        let file = super::super::source::open_for_reading(selected, true)?;
        self.chain.push(FileKey::of(&file)?);
        self.parts.push_selected(selected, file)?;
        Ok(())
    }

    fn resolve(&self, name: OsString) -> Result<Arc<super::super::source::PartFile>, ArchiveError> {
        let index = self.parts.files().len() as u64;
        self.parts.resolve(
            SidecarKind::Volume { index },
            SidecarReference::Derived(name),
            &self.chain,
            self.budget,
        )
    }

    /// Add the file `name` as the next volume. `None` when there is none.
    fn take(&mut self, name: OsString) -> Result<Option<PartSource>, ArchiveError> {
        self.budget.check()?;
        match self.resolve(name) {
            Ok(file) => {
                self.chain.push(file.key());
                Ok(Some(PartSource::new(Arc::clone(&self.parts), file)))
            }
            Err(ArchiveError::MissingSidecar { .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Leave out the last file, which is no volume of the set.
    fn forget_last(&mut self) {
        self.chain.pop();
        if let Some(last) = self.parts.files().last() {
            self.parts.forget(last);
        }
    }

    fn missing(&self, name: OsString) -> ArchiveError {
        self.resolve(name)
            .err()
            .unwrap_or(ArchiveError::SourceChanged)
    }
}

/// Where the selected file is, and which files beside it may be read.
#[derive(Clone, Copy)]
struct Place<'a> {
    selected: &'a Path,
    sidecars: Option<&'a SidecarPolicy>,
    budget: &'a TraversalBudget,
}

impl<'a> Place<'a> {
    fn finder(&self) -> Result<Finder<'a>, ArchiveError> {
        Finder::new(self.selected, self.sidecars, self.budget)
    }

    /// The volume before the one that is called `name`, and its name.
    fn before(&self, name: &OsStr) -> Result<Option<(OsString, PartSource)>, ArchiveError> {
        let Some(numbers) = Numbered::parse(name.as_encoded_bytes()) else {
            return Ok(None);
        };
        for name in numbers.before() {
            let mut finder = self.finder()?;
            finder.select(self.selected)?;
            if let Some(volume) = finder.take(name.clone())? {
                return Ok(Some((name, volume)));
            }
        }
        Ok(None)
    }
}

/// The first volume of the set that the selected file can belong to.
struct First {
    name: OsString,
    /// The volume before it, which its label asks for and that is not there.
    lacks: Option<OsString>,
}

impl First {
    /// Go back from the selected file, `source`, as long as the volumes do not
    /// start an archive.
    fn find(place: Place<'_>, source: &dyn ReadSource) -> Result<Self, ArchiveError> {
        let mut name = place.selected.file_name().unwrap_or_default().to_owned();
        let mut head = Head::read(source)?;
        loop {
            place.budget.check()?;
            let before = match place.before(&name)? {
                Some((before, volume)) => {
                    let other = Head::read(&volume)?;
                    let goes_back = head.rest.is_some()
                        || head.first == Found::Other
                        || other.first == Found::Other
                        || runs_on(&volume, &other, place.budget)?;
                    if goes_back {
                        (name, head) = (before, other);
                        continue;
                    }
                    None
                }
                None => Numbered::parse(name.as_encoded_bytes())
                    .and_then(|numbers| numbers.before().into_iter().next()),
            };
            let labeled = head.label.as_ref().is_some_and(|label| label.number > 1);
            if head.rest.is_none() {
                let lacks = before.filter(|_| labeled);
                return Ok(Self { name, lacks });
            }
            return Err(match before {
                Some(before) => place.finder()?.missing(before),
                None => ArchiveError::Unsupported(
                    "this file is a later volume of a TAR archive, and its name has no number that leads to the first one".into(),
                ),
            });
        }
    }
}

/// Whether the archive in `volume` goes on behind it, and not inside of a file.
fn runs_on(
    volume: &dyn ReadSource,
    head: &Head,
    budget: &TraversalBudget,
) -> Result<bool, ArchiveError> {
    let Some(mut walk) = Walk::alone(volume, head)? else {
        return Ok(true);
    };
    Ok(walk.go_on(volume, budget).is_ok() && walk.runs_on(volume.len()))
}

/// The set that a volume belongs to, joined.
pub(in crate::archive) struct VolumeSet {
    pub source: JoinedSource,
    pub volumes: usize,
    /// The first volume that only its name puts behind the one before it.
    pub by_name: Option<OsString>,
}

/// Where a row of volumes stops.
enum Stop {
    /// The archive ends.
    End,
    /// The volume with this name is not there.
    Missing(OsString),
    /// The file that comes next is another one, for this reason. Its header
    /// says that it is a volume.
    Wrong(String, bool),
}

/// The volumes that follow each other from the first one on.
struct Row {
    names: Vec<OsString>,
    source: JoinedSource,
    joints: Vec<Joint>,
    stop: Stop,
}

impl Row {
    fn follow(place: Place<'_>, first: &OsStr) -> Result<Self, ArchiveError> {
        let mut finder = place.finder()?;
        if place.selected.file_name() == Some(first) {
            finder.select(place.selected)?;
        } else if finder.take(first.to_owned())?.is_none() {
            return Err(finder.missing(first.to_owned()));
        }
        let mut row = Self {
            names: vec![first.to_owned()],
            source: JoinedSource::with_skips(Arc::clone(&finder.parts), &[])?,
            joints: Vec::new(),
            stop: Stop::End,
        };
        let mut namings = next_names(first.as_encoded_bytes());
        // An archive that is alone is not read here.
        let mut alone = true;
        for numbers in &namings {
            if finder.take(numbers.name(numbers.number))?.is_some() {
                finder.forget_last();
                alone = false;
                break;
            }
        }
        let missing = |namings: &[Numbered]| {
            let names = namings.first().map(|numbers| numbers.name(numbers.number));
            Stop::Missing(names.unwrap_or_default())
        };
        if alone {
            row.stop = missing(&namings);
            return Ok(row);
        }
        let mut label = Head::read(&row.source)?.label;
        let mut skips = vec![0];
        let mut walk = Walk::default();
        loop {
            walk.go_on(&row.source, place.budget)?;
            if walk.ended {
                return Ok(row);
            }
            let end = row.source.len();
            let mut next = None;
            let mut wrong = None;
            for numbers in &namings {
                let name = numbers.name(numbers.number);
                let Some(volume) = finder.take(name.clone())? else {
                    continue;
                };
                let head = Head::read(&volume)?;
                let mut skips = skips.clone();
                skips.push(head.data_at);
                let joined = JoinedSource::with_skips(Arc::clone(&finder.parts), &skips)?;
                if let Some(joint) = joint(&walk, end, label.as_ref(), &head, &joined)? {
                    next = Some((name, numbers.clone(), head, joint));
                    break;
                }
                finder.forget_last();
                if !matches!(wrong, Some(Stop::Wrong(_, true))) {
                    let name = name.to_string_lossy();
                    let message = match &walk.last {
                        Some(member) if walk.next > end => format!(
                            "“{}” is not continued in the volume “{name}”",
                            String::from_utf8_lossy(&member.name)
                        ),
                        _ => format!(
                            "the volume “{name}” does not go on where the one before it ends"
                        ),
                    };
                    wrong = Some(Stop::Wrong(message, head.rest.is_some()));
                }
            }
            let Some((name, numbers, head, joint)) = next else {
                // One zero block at the end of the last volume ends it as well.
                row.stop = if walk.zeros {
                    Stop::End
                } else {
                    wrong.unwrap_or_else(|| missing(&namings))
                };
                return Ok(row);
            };
            namings = numbers.following().into_iter().collect();
            label = head.label;
            skips.push(head.data_at);
            row.names.push(name);
            row.joints.push(joint);
            row.source = JoinedSource::with_skips(Arc::clone(&finder.parts), &skips)?;
        }
    }

    /// Whether these are volumes, and not archives of their own whose names
    /// count and that have no end marker. At least one header has to say so, or
    /// all have to have the size that GNU tar gives its volumes.
    fn is_set(&self, sizes: &[u64]) -> bool {
        self.joints.iter().any(|&joint| joint != Joint::ByName)
            || matches!(sizes, [first, between @ .., last]
                if between.iter().all(|size| size == first)
                    && last <= first
                    && first % RECORD == 0
                    && last % RECORD == 0)
    }
}

/// Whether an archive has its end, when that is known.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::archive) enum Ending {
    Unknown,
    There,
    Missing,
}

/// Whether `source` says by itself that it is a later volume, so that it is not
/// to be opened alone.
pub(in crate::archive) fn is_later_volume(source: &dyn ReadSource) -> Result<bool, ArchiveError> {
    Ok(Head::read(source)?.is_later())
}

/// Whether `name` is that of a TAR volume, `x-2.tar`, `x.tar-2` or `x.tar.002`,
/// and not that of a compressed TAR.
fn is_volume_name(name: &[u8]) -> bool {
    let name = name.to_ascii_lowercase();
    let after = name.windows(4).rposition(|part| part == b".tar");
    after.is_some_and(|at| {
        (name[at + 4..].iter()).all(|byte| byte.is_ascii_digit() || b"-._ ".contains(byte))
    })
}

/// Whether to look for other volumes beside a file whose start is `head`.
fn looks_beside(
    name: &[u8],
    source: &dyn ReadSource,
    head: &Head,
    ending: Ending,
    budget: &TraversalBudget,
) -> Result<bool, ArchiveError> {
    // It can start inside a long name, or have only the end of the archive. Many
    // other files start with zeros, such as disk images.
    if head.first != Found::Header {
        return Ok(is_volume_name(name));
    }
    if head.is_later() {
        return Ok(true);
    }
    let ends = match ending {
        Ending::There => true,
        Ending::Missing => false,
        Ending::Unknown => {
            let mut walk = Walk::default();
            walk.go_on(source, budget).is_ok() && (walk.ended || walk.zeros)
        }
    };
    // The last volume can start with a whole member and has the end.
    let numbered = || Numbered::parse(name).is_some_and(|numbers| numbers.number > 1);
    Ok(!ends || (!cfg!(target_os = "macos") && numbered()))
}

/// The volumes of the set that the file `selected` belongs to, joined. `None`
/// when it is an archive of its own, or no TAR.
///
/// A set that lacks its end is refused, and the missing or wrong volume is
/// named: what is there would look like the whole archive.
pub(in crate::archive) fn open_set(
    selected: &Path,
    source: &dyn ReadSource,
    ending: Ending,
    sidecars: Option<&SidecarPolicy>,
    budget: &TraversalBudget,
) -> Result<Option<VolumeSet>, ArchiveError> {
    let Some(name) = selected.file_name() else {
        return Ok(None);
    };
    let head = Head::read(source)?;
    if !looks_beside(name.as_encoded_bytes(), source, &head, ending, budget)? {
        return Ok(None);
    }
    let place = Place {
        selected,
        sidecars,
        budget,
    };
    let mut first = First::find(place, source)?;
    let mut row = Row::follow(place, &first.name);
    let holds = |row: &Result<Row, ArchiveError>| {
        (row.as_ref()).is_ok_and(|row| row.names.iter().any(|volume| volume == name))
    };
    if !holds(&row) {
        if head.rest.is_some() {
            return Err(match row?.stop {
                Stop::Wrong(message, _) => invalid(message),
                Stop::Missing(name) => place.finder()?.missing(name),
                Stop::End => invalid(format!(
                    "“{}” is a later volume of a TAR archive, and the files before it are not",
                    name.to_string_lossy()
                )),
            });
        }
        if head.first == Found::Other {
            return Ok(None);
        }
        first = First {
            name: name.to_owned(),
            lacks: None,
        };
        row = Row::follow(place, name);
    }
    let row = row?;
    let volumes = row.names.len();
    let sizes: Vec<_> = (row.source.parts().files().iter())
        .map(|file| file.len())
        .collect();
    match row.stop {
        Stop::Wrong(message, true) if volumes == 1 => Err(invalid(message)),
        _ if volumes == 1 || !row.is_set(&sizes) => Ok(None),
        Stop::Wrong(message, _) => Err(invalid(message)),
        Stop::Missing(name) => Err(place.finder()?.missing(name)),
        Stop::End => match first.lacks {
            Some(before) => Err(place.finder()?.missing(before)),
            None => Ok(Some(VolumeSet {
                source: row.source,
                volumes,
                by_name: (row.joints.iter())
                    .position(|&joint| joint != Joint::Marked)
                    .map(|at| row.names[at + 1].clone()),
            })),
        },
    }
}
