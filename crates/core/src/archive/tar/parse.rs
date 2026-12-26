//! Reading TAR headers in archive order: USTAR, POSIX.1-2001 PAX, GNU and
//! V7 layouts, their extension records, and the sparse-file maps of GNU tar.
//!
//! The walker reads one member's header records at a time from a
//! [`TarInput`] and leaves the input at the member's content. It keeps no
//! data, only the fields of each member, and its memory does not grow with
//! the size of the headers it reads:
//!
//! - PAX records are read as their bytes arrive. Of each key the walker
//!   interprets it keeps the last value, as tar does: a later record
//!   replaces an earlier one, in the same header or a later one. Of other
//!   keys it keeps the first [`SHOWN`] names for Info, never their values,
//!   and a CRC-32 of every record, so a save can compare them.
//! - Global records (`g`) are kept once for the walk, never copied into
//!   each member: a member records which global state applies to it.
//! - A sparse map of any size is checked as it arrives and moves to a file
//!   of the listing past a few thousand segments ([`super::sparse`]).
//!
//! One non-sparse value, GNU long name or link target the walker keeps is
//! limited to [`MAX_EXTENSION_BYTES`]. Every extension header is charged to
//! the caller's metadata budget, which a user-started open does not limit.

use crc32fast::Hasher;
use serde::{Deserialize, Serialize};

use super::super::stream::is_padding;
use super::super::{ArchiveError, apple_double};
use super::header::{
    self, BLOCK, BLOCK_BYTES, Block, HeaderFormat, NumberError, bytes, field, padded, text,
};
use super::index::MemberIndex;
use super::input::TarInput;
use super::pax::{self, RecordReader, RecordSink, Timestamp};
use super::sparse::{MapBuilder, MapStore, SparseMap};

/// The largest value, GNU long name or link target kept for one member.
pub(super) const MAX_EXTENSION_BYTES: u64 = 16 * 1024 * 1024;
/// What each kept member costs in the metadata budget besides its names,
/// for the fixed fields of its model.
const MEMBER_OVERHEAD: u64 = 256;
/// Key names Info shows of each kind; the rest are counted.
pub(super) const SHOWN: usize = 64;

/// What a member is, from its type flag.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(super) enum MemberKind {
    File,
    Directory,
    Symlink,
    HardLink,
    CharDevice,
    BlockDevice,
    Fifo,
    /// A type this reader does not interpret, such as a GNU multivolume
    /// continuation (`M`).
    Other(u8),
}

/// A member's place in the listing.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(super) enum Role {
    /// A listed entry.
    Entry,
    /// A PAX global header (`g`): its records apply to the members after it.
    Global,
    /// A GNU volume label (`V`).
    Label,
    /// The archive's own top folder, `./`, which names no output.
    Root,
}

/// Where a member's name was read from. A rename writes the name back in
/// the same place.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(super) enum NameSource {
    /// The header's name field, with the USTAR prefix where there is one.
    Header,
    /// A GNU `L` (or `K` for a link target) record.
    GnuLong,
    /// A PAX `path` (or `linkpath`) record.
    Pax,
    /// A PAX `GNU.sparse.name` record.
    SparseName,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(super) enum SparseFormat {
    /// Typeflag `S`, with the map in the header and extension blocks.
    OldGnu,
    /// PAX `GNU.sparse.offset` and `GNU.sparse.numbytes` pairs.
    Pax00,
    /// PAX `GNU.sparse.map`.
    Pax01,
    /// PAX 1.0: the map is text at the start of the data.
    Pax10,
}

impl SparseFormat {
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::OldGnu => "GNU (old)",
            Self::Pax00 => "GNU PAX 0.0",
            Self::Pax01 => "GNU PAX 0.1",
            Self::Pax10 => "GNU PAX 1.0",
        }
    }
}

/// The stored parts of a sparse file: data segments at logical offsets,
/// holes between them that read as zeros.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Sparse {
    pub format: SparseFormat,
    /// `(offset, length)` in logical order, not overlapping.
    pub map: SparseMap,
    pub segments: u64,
    /// CRC-32 of the pairs.
    pub map_crc: u32,
    /// Bytes of the map at the start of the data (PAX 1.0), padded.
    pub map_bytes: u64,
}

impl Sparse {
    /// The same map, wherever each is kept.
    pub(super) fn same(&self, other: &Self) -> bool {
        self.format == other.format
            && self.segments == other.segments
            && self.map_crc == other.map_crc
            && self.map_bytes == other.map_bytes
    }
}

/// The first [`SHOWN`] distinct items of a kind, and how many records of
/// that kind came after them.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(super) struct Shown<T> {
    pub items: Vec<T>,
    pub more: u64,
}

impl<T> Default for Shown<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            more: 0,
        }
    }
}

impl<T> Shown<T> {
    pub(super) fn is_empty(&self) -> bool {
        self.items.is_empty() && self.more == 0
    }
}

impl Shown<String> {
    pub(super) fn add(&mut self, key: &str) {
        if self.items.iter().any(|item| item == key) {
            return;
        }
        if self.items.len() < SHOWN {
            self.items.push(key.to_owned());
        } else {
            self.more += 1;
        }
    }
}

impl Shown<(String, u64)> {
    /// A later value of the same attribute replaces the earlier.
    fn set(&mut self, name: &str, length: u64) {
        if let Some(item) = self.items.iter_mut().find(|item| item.0 == name) {
            item.1 = length;
        } else if self.items.len() < SHOWN {
            self.items.push((name.to_owned(), length));
        } else {
            self.more += 1;
        }
    }
}

/// One member: its header records and the place of its data.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Member {
    pub role: Role,
    /// The first header record, extension records included.
    pub header_offset: u64,
    /// The first byte after the header records.
    pub data_offset: u64,
    /// Data bytes after the header records, before padding.
    pub stored_size: u64,
    /// CRC-32 of the header records, to recognize them on a later read.
    pub header_crc: u32,
    /// CRC-32 of the content as stored, from [`Self::content_offset`] on. A
    /// compressed TAR has it, as its listing decodes everything. A later
    /// decode that starts in the middle must give the same data.
    #[serde(default)]
    pub data_crc: Option<u32>,
    pub typeflag: u8,
    pub kind: MemberKind,
    pub format: HeaderFormat,
    pub name: Vec<u8>,
    pub name_source: NameSource,
    /// The name is UTF-8 by declaration: a PAX record without
    /// `hdrcharset=BINARY`.
    pub name_declared_utf8: bool,
    pub link: Vec<u8>,
    pub link_source: NameSource,
    /// The link target is UTF-8 by declaration, as for the name.
    pub link_declared_utf8: bool,
    /// The logical size: the expanded size of a sparse file.
    pub size: u64,
    pub mode: Option<u32>,
    pub uid: Option<u64>,
    pub gid: Option<u64>,
    pub uname: Vec<u8>,
    pub gname: Vec<u8>,
    pub mtime: Option<Timestamp>,
    pub atime: Option<Timestamp>,
    pub ctime: Option<Timestamp>,
    pub device: Option<(u64, u64)>,
    pub sparse: Option<Sparse>,
    /// Extended attribute names and value lengths.
    pub xattrs: Shown<(String, u64)>,
    /// ACL record keys present.
    pub acls: Shown<String>,
    /// PAX keys this reader does not interpret. A rewrite copies them
    /// unchanged.
    pub other_keys: Shown<String>,
    /// CRC-32 of the member's own PAX records other than its name and link
    /// target, in order: what a rename must keep.
    pub records_crc: u32,
    /// CRC-32 of the global records in effect for this member.
    pub globals_crc: u32,
    /// The header offset of the last global header before this member.
    pub global_at: Option<u64>,
    /// The member uses GNU extensions: `L`/`K` records, base-256 numbers,
    /// a GNU header or sparse map.
    pub gnu: bool,
    /// The member has PAX records of its own.
    pub pax: bool,
    /// Its PAX extended headers (`x`), which a rename rewrites; the new
    /// name goes in the last, the only one GNU tar reads.
    pub pax_headers: u32,
    pub warnings: Vec<String>,
    /// For a regular file named `._name`, what the listing found in its
    /// data as it passed it: AppleDouble that holds only metadata, which
    /// is macOS metadata when a member `name` is beside it, or why it is an
    /// ordinary file.
    #[serde(default)]
    pub apple_double: Option<ListedAppleDouble>,
}

/// What the listing found in a regular file named `._name`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(super) enum ListedAppleDouble {
    /// AppleDouble that holds only metadata, and what it carries.
    Metadata(apple_double::AppleDoubleSummary),
    /// Its data does not start with the AppleDouble header.
    NoHeader,
    /// It starts with the header but is larger than a member read as
    /// metadata.
    TooLarge,
    /// It starts with the header but holds something else too, or is
    /// damaged: why.
    NotMetadata(String),
}

impl Member {
    /// The first byte of the content, after a PAX 1.0 sparse map.
    pub(super) fn content_offset(&self) -> u64 {
        self.data_offset + self.sparse.as_ref().map_or(0, |sparse| sparse.map_bytes)
    }

    /// The first byte after this member's padded data.
    pub(super) fn end_offset(&self) -> u64 {
        // Checked when the member was read.
        self.data_offset + padded(self.stored_size).unwrap_or(u64::MAX - self.data_offset)
    }
}

/// How the archive ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum End {
    /// Two zero blocks, as POSIX requires.
    Marker,
    /// One zero block, then the end of the data or more zero bytes.
    SingleBlock,
    /// Fewer bytes than a block, all of them padding.
    Padding,
    /// The data ended at a header boundary without a zero block.
    Missing,
}

/// The limits a walk keeps to.
#[derive(Clone, Copy, Debug)]
pub(super) struct WalkBudget {
    pub max_metadata: u64,
    pub max_members: u64,
}

/// PAX keys whose last value the walker keeps.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Key {
    Path,
    Linkpath,
    Size,
    Mtime,
    Atime,
    Ctime,
    Uid,
    Gid,
    Uname,
    Gname,
    Hdrcharset,
    SparseMajor,
    SparseMinor,
    SparseName,
    SparseRealsize,
    SparseSize,
    SparseNumblocks,
    VolumeLabel,
}

const KEYS: [(&str, Key); 18] = [
    ("path", Key::Path),
    ("linkpath", Key::Linkpath),
    ("size", Key::Size),
    ("mtime", Key::Mtime),
    ("atime", Key::Atime),
    ("ctime", Key::Ctime),
    ("uid", Key::Uid),
    ("gid", Key::Gid),
    ("uname", Key::Uname),
    ("gname", Key::Gname),
    ("hdrcharset", Key::Hdrcharset),
    ("GNU.sparse.major", Key::SparseMajor),
    ("GNU.sparse.minor", Key::SparseMinor),
    ("GNU.sparse.name", Key::SparseName),
    ("GNU.sparse.realsize", Key::SparseRealsize),
    ("GNU.sparse.size", Key::SparseSize),
    ("GNU.sparse.numblocks", Key::SparseNumblocks),
    ("GNU.volume.label", Key::VolumeLabel),
];

fn kept(key: &str) -> Option<Key> {
    KEYS.iter()
        .find(|(name, _)| *name == key)
        .map(|&(_, key)| key)
}

/// The last value of each kept key; an empty value deletes the key.
type Values = [Option<Vec<u8>>; KEYS.len()];

/// Records that name the member, which a rename replaces.
fn names_member(key: &str) -> bool {
    matches!(key, "path" | "linkpath" | "GNU.sparse.name")
}

pub(super) fn is_xattr(key: &str) -> Option<&str> {
    key.strip_prefix("SCHILY.xattr.")
        .or_else(|| key.strip_prefix("LIBARCHIVE.xattr."))
}

pub(super) fn is_acl(key: &str) -> bool {
    key.starts_with("SCHILY.acl.")
}

/// Sparse pairs as their records arrive: GNU 0.0 `GNU.sparse.offset` and
/// `GNU.sparse.numbytes` records, or the text of a `GNU.sparse.map` record.
#[derive(Debug, Default)]
struct Pairs {
    builder: MapBuilder,
    /// An offset waiting for its length.
    pending: Option<u64>,
    /// The first problem, reported if the member uses this map.
    error: Option<String>,
    /// The number being read from map text.
    number: u64,
    digits: usize,
}

impl Pairs {
    fn fail(&mut self, message: &str) {
        self.error.get_or_insert_with(|| message.to_owned());
    }

    /// The next number: an offset, then its length.
    fn number(&mut self, maps: &MapStore, value: u64) {
        match self.pending.take() {
            None => self.pending = Some(value),
            Some(offset) => {
                if let Err(message) = self.builder.push(maps, offset, value) {
                    self.fail(&message);
                }
            }
        }
    }

    fn text(&mut self, maps: &MapStore, bytes: &[u8]) {
        for &byte in bytes {
            if self.error.is_some() {
                return;
            }
            match byte {
                b',' => self.end_number(maps),
                b'0'..=b'9' => {
                    match self
                        .number
                        .checked_mul(10)
                        .and_then(|value| value.checked_add(u64::from(byte - b'0')))
                    {
                        Some(value) => self.number = value,
                        None => self.fail("has an unreadable GNU.sparse.map"),
                    }
                    self.digits += 1;
                }
                _ => self.fail("has an unreadable GNU.sparse.map"),
            }
        }
    }

    fn end_number(&mut self, maps: &MapStore) {
        if self.digits == 0 {
            self.fail("has an unreadable GNU.sparse.map");
            return;
        }
        let value = std::mem::take(&mut self.number);
        self.digits = 0;
        self.number(maps, value);
    }

    fn end_text(&mut self, maps: &MapStore) {
        if self.error.is_none() {
            self.end_number(maps);
        }
        if self.pending.is_some() {
            self.fail("has an unreadable GNU.sparse.map");
        }
    }
}

/// What the walker keeps of one member's own PAX records.
#[derive(Default)]
struct Local {
    values: Values,
    has_comment: bool,
    other: Shown<String>,
    xattrs: Shown<(String, u64)>,
    acls: Shown<String>,
    digest: Hasher,
    /// The member has PAX records of its own.
    any: bool,
    /// Its extended headers.
    headers: u32,
    pax00: Option<Pairs>,
    /// A `GNU.sparse.numbytes` came before any offset.
    orphan_numbytes: bool,
    /// The last `GNU.sparse.map` record.
    pax01: Option<Pairs>,
}

impl Local {
    /// The member's own value only: keys that describe one member, which a
    /// global header must not set for every member.
    fn local(&self, key: Key) -> Option<&[u8]> {
        self.values[key as usize]
            .as_deref()
            .filter(|value| !value.is_empty())
    }
}

/// The value being read.
enum Current {
    Skip,
    Value(Key, Vec<u8>),
    Map,
    Offset(Vec<u8>),
    Numbytes(Vec<u8>),
}

fn too_long(key: &str, length: u64) -> ArchiveError {
    ArchiveError::LimitExceeded(format!(
        "a TAR PAX {key} record of {length} bytes is larger than the limit of \
         {MAX_EXTENSION_BYTES} bytes"
    ))
}

/// Reads a member's own records (`x`) into [`Local`].
struct LocalSink<'a> {
    local: &'a mut Local,
    maps: &'a MapStore,
    current: Current,
    digest: bool,
}

impl RecordSink for LocalSink<'_> {
    fn key(&mut self, _digits: &[u8], key: &str, value_len: u64) -> Result<(), ArchiveError> {
        self.local.has_comment |= key == "comment" && value_len != 0;
        self.digest = !names_member(key);
        if self.digest {
            self.local.digest.update(key.as_bytes());
            self.local.digest.update(b"=");
        }
        self.current = if let Some(kept) = kept(key) {
            if value_len > MAX_EXTENSION_BYTES {
                return Err(too_long(key, value_len));
            }
            Current::Value(kept, Vec::with_capacity(value_len as usize))
        } else if key == "GNU.sparse.map" {
            // A later map replaces an earlier one; an empty one deletes it.
            self.local.pax01 = (value_len > 0).then(Pairs::default);
            Current::Map
        } else if key == "GNU.sparse.offset" {
            Current::Offset(Vec::new())
        } else if key == "GNU.sparse.numbytes" {
            Current::Numbytes(Vec::new())
        } else {
            if let Some(attribute) = is_xattr(key) {
                self.local.xattrs.set(attribute, value_len);
            } else if is_acl(key) {
                self.local.acls.add(key);
            } else if !key.starts_with("GNU.sparse.") {
                self.local.other.add(key);
            }
            Current::Skip
        };
        Ok(())
    }

    fn value(&mut self, bytes: &[u8]) -> Result<(), ArchiveError> {
        if self.digest {
            self.local.digest.update(bytes);
        }
        match &mut self.current {
            Current::Skip => {}
            Current::Value(_, value) => value.extend_from_slice(bytes),
            Current::Map => {
                if let Some(pairs) = &mut self.local.pax01 {
                    pairs.text(self.maps, bytes);
                }
            }
            Current::Offset(value) | Current::Numbytes(value) => {
                // A number has at most 20 digits; longer is unreadable.
                if value.len() + bytes.len() <= 24 {
                    value.extend_from_slice(bytes);
                } else {
                    value.clear();
                    value.push(b'x');
                }
            }
        }
        Ok(())
    }

    fn end(&mut self) -> Result<(), ArchiveError> {
        if self.digest {
            self.local.digest.update(b"\n");
        }
        match std::mem::replace(&mut self.current, Current::Skip) {
            Current::Skip => {}
            Current::Value(key, value) => self.local.values[key as usize] = Some(value),
            Current::Map => {
                if let Some(pairs) = &mut self.local.pax01 {
                    pairs.end_text(self.maps);
                }
            }
            Current::Offset(value) => {
                let orphan = self.local.orphan_numbytes;
                let pairs = self.local.pax00.get_or_insert_with(|| {
                    let mut pairs = Pairs::default();
                    if orphan {
                        pairs.fail("has GNU.sparse.numbytes without an offset");
                    }
                    pairs
                });
                match pax::number(&value) {
                    Some(offset) if pairs.pending.is_none() => pairs.pending = Some(offset),
                    Some(_) => pairs.fail("has GNU.sparse.offset without a size"),
                    None => pairs.fail("has an unreadable GNU.sparse.offset"),
                }
            }
            Current::Numbytes(value) => match &mut self.local.pax00 {
                None => self.local.orphan_numbytes = true,
                Some(pairs) => match (pairs.pending.is_some(), pax::number(&value)) {
                    (false, _) => pairs.fail("has GNU.sparse.numbytes without an offset"),
                    (true, None) => pairs.fail("has an unreadable GNU.sparse.numbytes"),
                    (true, Some(length)) => pairs.number(self.maps, length),
                },
            },
        }
        Ok(())
    }
}

/// The global records in effect, kept once for the walk.
#[derive(Debug, Default)]
struct Globals {
    values: Values,
    /// CRC-32 of every global record so far, in order.
    digest: u32,
    /// The header offset of the last global header.
    at: Option<u64>,
}

impl Globals {
    fn value(&self, key: Key) -> Option<&[u8]> {
        self.values[key as usize].as_deref()
    }
}

/// What one global header holds, for its own member in the listing.
#[derive(Default)]
struct GlobalSummary {
    has_comment: bool,
    other: Shown<String>,
    xattrs: Shown<(String, u64)>,
    acls: Shown<String>,
    crc: u32,
}

/// Reads a global header (`g`) into the walk's [`Globals`].
struct GlobalSink<'a> {
    values: &'a mut Values,
    summary: GlobalSummary,
    digest: Hasher,
    own: Hasher,
    current: Option<(Key, Vec<u8>)>,
}

impl RecordSink for GlobalSink<'_> {
    fn key(&mut self, _digits: &[u8], key: &str, value_len: u64) -> Result<(), ArchiveError> {
        self.summary.has_comment |= key == "comment" && value_len != 0;
        for hasher in [&mut self.digest, &mut self.own] {
            hasher.update(key.as_bytes());
            hasher.update(b"=");
        }
        self.current = None;
        match kept(key) {
            // A sparse map belongs to one member, never to all of them.
            Some(Key::SparseMajor | Key::SparseMinor | Key::SparseName)
            | Some(Key::SparseRealsize | Key::SparseSize | Key::SparseNumblocks) => {}
            Some(kept) => {
                if value_len > MAX_EXTENSION_BYTES {
                    return Err(too_long(key, value_len));
                }
                self.current = Some((kept, Vec::with_capacity(value_len as usize)));
            }
            None => {
                if let Some(attribute) = is_xattr(key) {
                    self.summary.xattrs.set(attribute, value_len);
                } else if is_acl(key) {
                    self.summary.acls.add(key);
                } else if !key.starts_with("GNU.sparse.") {
                    self.summary.other.add(key);
                }
            }
        }
        Ok(())
    }

    fn value(&mut self, bytes: &[u8]) -> Result<(), ArchiveError> {
        self.digest.update(bytes);
        self.own.update(bytes);
        if let Some((_, value)) = &mut self.current {
            value.extend_from_slice(bytes);
        }
        Ok(())
    }

    fn end(&mut self) -> Result<(), ArchiveError> {
        self.digest.update(b"\n");
        self.own.update(b"\n");
        if let Some((key, value)) = self.current.take() {
            self.values[key as usize] = (!value.is_empty()).then_some(value);
        }
        Ok(())
    }
}

/// Reads members in order.
pub(super) struct Walker {
    globals: Globals,
    metadata_left: u64,
    members_left: u64,
    /// The sparse maps too large to keep with their members.
    pub maps: MapStore,
    pub end: Option<End>,
    /// Where the end marker starts: the first byte after the last member.
    pub end_offset: u64,
    /// Non-zero bytes after the end marker.
    pub trailing_data: bool,
    pub has_pax_comments: bool,
}

fn invalid(offset: u64, message: impl std::fmt::Display) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("the TAR header at byte {offset} {message}"))
}

pub(super) fn truncated(offset: u64) -> ArchiveError {
    ArchiveError::InvalidArchive(format!(
        "the TAR data ends inside the member that starts at byte {offset}"
    ))
}

fn metadata_limit() -> ArchiveError {
    ArchiveError::LimitExceeded("TAR metadata bytes".into())
}

fn number_error(offset: u64, what: &str, error: NumberError) -> ArchiveError {
    match error {
        NumberError::Invalid => invalid(offset, format!("has an unreadable {what} field")),
        NumberError::Overflow => invalid(offset, format!("has a {what} field that is too large")),
    }
}

/// Read the `size` data bytes of an extended header into `sink`, as they
/// arrive, and the padding after them.
fn read_records(
    input: &mut dyn TarInput,
    crc: &mut Hasher,
    (size, start, offset): (u64, u64, u64),
    sink: &mut dyn RecordSink,
) -> Result<(), ArchiveError> {
    let damaged = |error| match error {
        ArchiveError::InvalidArchive(message) => invalid(offset, message),
        other => other,
    };
    let mut reader = RecordReader::new(size);
    let padded_size = padded(size).ok_or_else(|| truncated(start))?;
    // As large as the records and their padding, up to 64 KiB: most are a
    // few dozen bytes, and a zeroed buffer of 64 KiB for each costs more
    // than reading them.
    let mut buffer = vec![0_u8; padded_size.min(64 * 1024) as usize];
    let mut left = size;
    while left > 0 {
        input.check()?;
        let step = left.min(buffer.len() as u64) as usize;
        if input.read_full(&mut buffer[..step])? != step {
            return Err(truncated(start));
        }
        crc.update(&buffer[..step]);
        reader.feed(&buffer[..step], sink).map_err(damaged)?;
        left -= step as u64;
    }
    reader.finish().map_err(damaged)?;
    let pad = (padded_size - size) as usize;
    if input.read_full(&mut buffer[..pad])? != pad {
        return Err(truncated(start));
    }
    crc.update(&buffer[..pad]);
    Ok(())
}

impl Walker {
    pub(super) fn new(budget: WalkBudget) -> Self {
        Self {
            globals: Globals::default(),
            metadata_left: budget.max_metadata,
            members_left: budget.max_members,
            maps: MapStore::default(),
            end: None,
            end_offset: 0,
            trailing_data: false,
            has_pax_comments: false,
        }
    }

    fn charge(&mut self, bytes: u64) -> Result<(), ArchiveError> {
        self.metadata_left = self
            .metadata_left
            .checked_sub(bytes)
            .ok_or_else(metadata_limit)?;
        Ok(())
    }

    /// Read a block, adding it to `crc`. Without one, how the data ends;
    /// an error when it ends inside a block.
    fn block(
        input: &mut dyn TarInput,
        crc: &mut Hasher,
        start: u64,
    ) -> Result<Result<Block, End>, ArchiveError> {
        let mut block = [0; BLOCK_BYTES];
        match input.read_full(&mut block)? {
            0 => Ok(Err(End::Missing)),
            BLOCK_BYTES => {
                crc.update(&block);
                Ok(Ok(block))
            }
            read if block[..read].iter().all(|&byte| is_padding(byte)) => Ok(Err(End::Padding)),
            _ => Err(truncated(start)),
        }
    }

    /// Read a GNU long name or link target, charged to the budget.
    fn long_name(
        &mut self,
        input: &mut dyn TarInput,
        crc: &mut Hasher,
        size: u64,
        start: u64,
    ) -> Result<Vec<u8>, ArchiveError> {
        if size > MAX_EXTENSION_BYTES {
            return Err(ArchiveError::LimitExceeded(format!(
                "a TAR long name of {size} bytes is larger than the limit of \
                 {MAX_EXTENSION_BYTES} bytes"
            )));
        }
        self.charge(size)?;
        let length = padded(size).ok_or_else(|| truncated(start))? as usize;
        let mut data = vec![0; length];
        if input.read_full(&mut data)? != length {
            return Err(truncated(start));
        }
        crc.update(&data);
        data.truncate(size as usize);
        let end = data
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(data.len());
        data.truncate(end);
        Ok(data)
    }

    /// Read the next member, leaving `input` at its content. `None` at the
    /// end of the archive, with [`Self::end`] set.
    pub(super) fn next(
        &mut self,
        input: &mut dyn TarInput,
    ) -> Result<Option<Member>, ArchiveError> {
        if self.end.is_some() {
            return Ok(None);
        }
        let start = input.position();
        let mut crc = Hasher::new();
        let mut local = Local::default();
        let mut long_name: Option<Vec<u8>> = None;
        let mut long_link: Option<Vec<u8>> = None;
        loop {
            let offset = input.position();
            let block = match Self::block(input, &mut crc, start)? {
                Ok(block) => block,
                Err(_) if offset != start => return Err(truncated(start)),
                Err(end) => {
                    self.finish(end, start);
                    return Ok(None);
                }
            };
            if header::is_zero(&block) {
                if offset != start {
                    return Err(invalid(offset, "is empty after extension records"));
                }
                self.end_marker(input, start)?;
                return Ok(None);
            }
            if !header::checksum_matches(&block) {
                return Err(invalid(offset, "has a checksum that does not match"));
            }
            let size = header::unsigned(bytes(&block, field::SIZE))
                .map_err(|error| number_error(offset, "size", error))?
                .unwrap_or(0);
            match block[field::TYPEFLAG] {
                b'x' | b'X' => {
                    self.charge(size)?;
                    local.any = true;
                    local.headers += 1;
                    let mut sink = LocalSink {
                        local: &mut local,
                        maps: &self.maps,
                        current: Current::Skip,
                        digest: false,
                    };
                    read_records(input, &mut crc, (size, start, offset), &mut sink)?;
                    self.has_pax_comments |= local.has_comment;
                }
                b'g' => {
                    self.charge(size)?;
                    let mut values = self.globals.values.clone();
                    let mut sink = GlobalSink {
                        values: &mut values,
                        summary: GlobalSummary::default(),
                        digest: Hasher::new(),
                        own: Hasher::new(),
                        current: None,
                    };
                    sink.digest.update(&self.globals.digest.to_le_bytes());
                    read_records(input, &mut crc, (size, start, offset), &mut sink)?;
                    let GlobalSink {
                        mut summary,
                        digest,
                        own,
                        ..
                    } = sink;
                    self.has_pax_comments |= summary.has_comment;
                    summary.crc = own.finalize();
                    self.globals.values = values;
                    self.globals.digest = digest.finalize();
                    self.globals.at = Some(offset);
                    if offset == start {
                        // A global header on its own is a member a rewrite
                        // keeps in place.
                        self.take_member()?;
                        let end = input.position();
                        let label = &self.globals.values[Key::VolumeLabel as usize];
                        let label = label.clone().unwrap_or_default();
                        let mut member = self.global(start, end, crc.finalize(), &block, summary);
                        // It names no other member, so its link has room for
                        // the label that it gives the archive.
                        member.link = label;
                        return Ok(Some(member));
                    }
                }
                b'L' => long_name = Some(self.long_name(input, &mut crc, size, start)?),
                b'K' => long_link = Some(self.long_name(input, &mut crc, size, start)?),
                _ => {
                    self.take_member()?;
                    let mut member = self.member(
                        input,
                        &mut crc,
                        (start, offset),
                        &block,
                        Extensions {
                            local,
                            long_name,
                            long_link,
                        },
                    )?;
                    member.header_crc = crc.finalize();
                    self.charge(
                        MEMBER_OVERHEAD
                            + (member.name.len()
                                + member.link.len()
                                + member.uname.len()
                                + member.gname.len()) as u64,
                    )?;
                    return Ok(Some(member));
                }
            }
        }
    }

    fn take_member(&mut self) -> Result<(), ArchiveError> {
        self.members_left = self
            .members_left
            .checked_sub(1)
            .ok_or_else(|| ArchiveError::LimitExceeded("TAR member count".into()))?;
        Ok(())
    }

    fn finish(&mut self, end: End, offset: u64) {
        self.end = Some(end);
        self.end_offset = offset;
    }

    /// After a zero block: a second zero block ends the archive. Any bytes
    /// after it are padding to the record size, or trailing data.
    fn end_marker(&mut self, input: &mut dyn TarInput, start: u64) -> Result<(), ArchiveError> {
        let mut block = [0; BLOCK_BYTES];
        let read = input.read_full(&mut block)?;
        let end = if read == BLOCK_BYTES && header::is_zero(&block) {
            End::Marker
        } else {
            End::SingleBlock
        };
        if block[..read].iter().any(|&byte| byte != 0) {
            self.trailing_data = true;
        }
        self.finish(end, start);
        Ok(())
    }

    /// Read what follows the end marker, up to the end of the data, to tell
    /// record padding from trailing data. Raw files seek past it instead.
    pub(super) fn scan_trailing(&mut self, input: &mut dyn TarInput) -> Result<(), ArchiveError> {
        let mut buffer = vec![0; 64 * 1024];
        loop {
            let read = input.read(&mut buffer)?;
            if read == 0 {
                return Ok(());
            }
            if buffer[..read].iter().any(|&byte| byte != 0) {
                self.trailing_data = true;
            }
        }
    }

    fn global(
        &self,
        start: u64,
        end: u64,
        crc: u32,
        block: &Block,
        summary: GlobalSummary,
    ) -> Member {
        Member {
            role: Role::Global,
            header_offset: start,
            data_offset: end,
            stored_size: 0,
            header_crc: crc,
            data_crc: None,
            typeflag: b'g',
            kind: MemberKind::Other(b'g'),
            format: HeaderFormat::of(block),
            name: text(block, field::NAME).to_vec(),
            name_source: NameSource::Header,
            name_declared_utf8: false,
            link: Vec::new(),
            link_source: NameSource::Header,
            link_declared_utf8: false,
            size: 0,
            mode: None,
            uid: None,
            gid: None,
            uname: Vec::new(),
            gname: Vec::new(),
            mtime: None,
            atime: None,
            ctime: None,
            device: None,
            sparse: None,
            xattrs: summary.xattrs,
            acls: summary.acls,
            other_keys: summary.other,
            records_crc: summary.crc,
            globals_crc: self.globals.digest,
            global_at: self.globals.at,
            gnu: false,
            pax: true,
            pax_headers: 0,
            warnings: Vec::new(),
            apple_double: None,
        }
    }

    #[allow(clippy::too_many_lines)]
    fn member(
        &mut self,
        input: &mut dyn TarInput,
        crc: &mut Hasher,
        (start, offset): (u64, u64),
        block: &Block,
        extensions: Extensions,
    ) -> Result<Member, ArchiveError> {
        let Extensions {
            mut local,
            long_name,
            long_link,
        } = extensions;
        let globals = std::mem::take(&mut self.globals);
        // Only one map applies; the others are dropped before it is read,
        // so one map at a time grows the map file.
        let mut pax00 = local.pax00.take();
        let mut pax01 = local.pax01.take();
        let result = (|| {
            let format = HeaderFormat::of(block);
            let typeflag = block[field::TYPEFLAG];
            let mut gnu = format == HeaderFormat::Gnu || long_name.is_some() || long_link.is_some();
            let mut warnings = Vec::new();
            // The member's own value, unless it is empty, which deletes the
            // key; then the global one.
            let value = |key: Key| -> Option<&[u8]> {
                match &local.values[key as usize] {
                    Some(value) if value.is_empty() => None,
                    Some(value) => Some(value),
                    None => globals.value(key),
                }
            };
            let number = |range, what: &str| {
                let field = bytes(block, range);
                if field.first().is_some_and(|&byte| byte & 0x80 != 0) {
                    // Base-256 is a GNU extension.
                    return header::unsigned(field)
                        .map(|value| (value, true))
                        .map_err(|error| number_error(offset, what, error));
                }
                header::unsigned(field)
                    .map(|value| (value, false))
                    .map_err(|error| number_error(offset, what, error))
            };
            let pax_number = |key: Key,
                              found: Option<&[u8]>|
             -> Result<Option<u64>, ArchiveError> {
                found
                    .map(|bytes| {
                        pax::number(bytes).ok_or_else(|| {
                            invalid(
                                offset,
                                format!("has an unreadable PAX {} record", KEYS[key as usize].0),
                            )
                        })
                    })
                    .transpose()
            };
            let pax_time = |key: Key| -> Result<Option<Timestamp>, ArchiveError> {
                value(key)
                    .map(|bytes| {
                        std::str::from_utf8(bytes)
                            .ok()
                            .and_then(Timestamp::parse)
                            .ok_or_else(|| {
                                invalid(
                                    offset,
                                    format!(
                                        "has an unreadable PAX {} record",
                                        KEYS[key as usize].0
                                    ),
                                )
                            })
                    })
                    .transpose()
            };

            let binary = value(Key::Hdrcharset) == Some(b"BINARY".as_slice());
            for key in [Key::Path, Key::Linkpath, Key::Size] {
                if globals.value(key).is_some() {
                    warnings.push(format!(
                        "A PAX global header sets {}, which describes one member; it is not applied.",
                        KEYS[key as usize].0
                    ));
                }
            }

            // The name: PAX, then GNU long name, then the header.
            let header_name = || -> Vec<u8> {
                let name = text(block, field::NAME);
                let prefix = match format {
                    HeaderFormat::Ustar => text(block, field::PREFIX),
                    HeaderFormat::Star => text(block, field::STAR_PREFIX),
                    HeaderFormat::Gnu | HeaderFormat::V7 => &[],
                };
                if prefix.is_empty() {
                    name.to_vec()
                } else {
                    let mut joined = prefix.to_vec();
                    joined.push(b'/');
                    joined.extend_from_slice(name);
                    joined
                }
            };
            let (mut name, mut name_source, mut name_declared_utf8) =
                if let Some(path) = local.local(Key::Path) {
                    (path.to_vec(), NameSource::Pax, !binary)
                } else if let Some(long) = long_name {
                    (long, NameSource::GnuLong, false)
                } else {
                    (header_name(), NameSource::Header, false)
                };
            let (link, link_source, link_declared_utf8) =
                if let Some(path) = local.local(Key::Linkpath) {
                    (path.to_vec(), NameSource::Pax, !binary)
                } else if let Some(long) = long_link {
                    (long, NameSource::GnuLong, false)
                } else {
                    (
                        text(block, field::LINKNAME).to_vec(),
                        NameSource::Header,
                        false,
                    )
                };

            let (header_size, base256_size) = number(field::SIZE, "size")?;
            gnu |= base256_size;
            let stored_size = match pax_number(Key::Size, local.local(Key::Size))? {
                Some(size) => size,
                None => header_size.unwrap_or(0),
            };
            let (mode, base_mode) = number(field::MODE, "mode")?;
            let (uid, base_uid) = number(field::UID, "uid")?;
            let (gid, base_gid) = number(field::GID, "gid")?;
            gnu |= base_mode || base_uid || base_gid;
            let uid = pax_number(Key::Uid, value(Key::Uid))?.or(uid);
            let gid = pax_number(Key::Gid, value(Key::Gid))?.or(gid);
            let mtime = match pax_time(Key::Mtime)? {
                Some(time) => Some(time),
                None => {
                    let field = bytes(block, field::MTIME);
                    gnu |= field.first().is_some_and(|&byte| byte & 0x80 != 0);
                    header::signed(field)
                        .map_err(|error| number_error(offset, "mtime", error))?
                        .map(Timestamp::whole)
                }
            };
            let header_time = |range| -> Option<Timestamp> {
                header::signed(bytes(block, range))
                    .ok()
                    .flatten()
                    .filter(|&seconds| seconds != 0)
                    .map(Timestamp::whole)
            };
            let (gnu_atime, gnu_ctime) = match format {
                HeaderFormat::Gnu => (header_time(field::GNU_ATIME), header_time(field::GNU_CTIME)),
                HeaderFormat::Star => (header_time((476, 12)), header_time((488, 12))),
                _ => (None, None),
            };
            let atime = pax_time(Key::Atime)?.or(gnu_atime);
            let ctime = pax_time(Key::Ctime)?.or(gnu_ctime);
            let owner_name = |key: Key, range| -> Vec<u8> {
                value(key).map_or_else(
                    || {
                        if format == HeaderFormat::V7 {
                            Vec::new()
                        } else {
                            text(block, range).to_vec()
                        }
                    },
                    <[u8]>::to_vec,
                )
            };
            let uname = owner_name(Key::Uname, field::UNAME);
            let gname = owner_name(Key::Gname, field::GNAME);

            let kind = match typeflag {
                b'0' | 0 | b'7' if name.ends_with(b"/") => MemberKind::Directory,
                b'0' | 0 | b'7' => MemberKind::File,
                b'1' => MemberKind::HardLink,
                b'2' => MemberKind::Symlink,
                b'3' => MemberKind::CharDevice,
                b'4' => MemberKind::BlockDevice,
                b'5' => MemberKind::Directory,
                b'6' => MemberKind::Fifo,
                b'S' => {
                    gnu = true;
                    MemberKind::File
                }
                b'D' => {
                    gnu = true;
                    MemberKind::Directory
                }
                b'V' => {
                    gnu = true;
                    MemberKind::Other(b'V')
                }
                other => {
                    if other.is_ascii_uppercase() {
                        gnu = true;
                    }
                    MemberKind::Other(other)
                }
            };
            let device = if matches!(kind, MemberKind::CharDevice | MemberKind::BlockDevice)
                && format != HeaderFormat::V7
            {
                let (major, _) = number(field::DEVMAJOR, "device major")?;
                let (minor, _) = number(field::DEVMINOR, "device minor")?;
                Some((major.unwrap_or(0), minor.unwrap_or(0)))
            } else {
                None
            };

            // Data follows every header except a directory's, as GNU tar
            // reads it; a GNU dump directory (`D`) carries its listing.
            let stored_size = if typeflag == b'5' {
                if stored_size != 0 {
                    warnings.push(format!(
                        "The folder header records {stored_size} bytes of data, which are not read."
                    ));
                }
                0
            } else {
                stored_size
            };
            padded(stored_size)
                .and_then(|padded| input.position().checked_add(padded))
                .ok_or_else(|| invalid(offset, "has a size that is too large"))?;

            // Sparse maps.
            let mut size = stored_size;
            let mut map = None;
            let mut map_bytes = 0;
            let mut data_offset = input.position();
            let pax10 = match (local.local(Key::SparseMajor), local.local(Key::SparseMinor)) {
                (Some(major), Some(minor)) => Some((major.to_vec(), minor.to_vec())),
                _ => None,
            };
            let pax_size = |key: Key| -> Result<u64, ArchiveError> {
                pax_number(key, local.local(key))?.ok_or_else(|| {
                    invalid(
                        offset,
                        format!("has a sparse map without {}", KEYS[key as usize].0),
                    )
                })
            };
            if typeflag == b'S' {
                pax00 = None;
                pax01 = None;
                let mut builder = MapBuilder::default();
                let mut more = old_gnu_entries(
                    &block[field::GNU_SPARSE..field::GNU_SPARSE + 4 * 24],
                    offset,
                    &mut builder,
                    &self.maps,
                )? && block[field::GNU_IS_EXTENDED] != 0;
                while more {
                    let Ok(extension) = Self::block(input, crc, start)? else {
                        return Err(truncated(start));
                    };
                    self.charge(BLOCK)?;
                    more =
                        old_gnu_entries(&extension[..21 * 24], offset, &mut builder, &self.maps)?
                            && extension[504] != 0;
                }
                size = header::unsigned(bytes(block, field::GNU_REALSIZE))
                    .map_err(|error| number_error(offset, "real size", error))?
                    .unwrap_or(stored_size);
                data_offset = input.position();
                map = Some((SparseFormat::OldGnu, builder));
            } else if let Some((major, minor)) = pax10 {
                pax00 = None;
                pax01 = None;
                if major != b"1" || minor != b"0" {
                    return Err(ArchiveError::Unsupported(format!(
                        "the member at byte {start} uses GNU sparse format {}.{}, which this \
                         reader does not know",
                        String::from_utf8_lossy(&major),
                        String::from_utf8_lossy(&minor)
                    )));
                }
                size = pax_size(Key::SparseRealsize)?;
                let (builder, used) = self.read_pax10_map(input, start, stored_size)?;
                map_bytes = used;
                map = Some((SparseFormat::Pax10, builder));
            } else if let Some(pairs) = pax01.take() {
                pax00 = None;
                size = pax_size(Key::SparseSize)?;
                if let Some(message) = pairs.error {
                    return Err(invalid(offset, message));
                }
                map = Some((SparseFormat::Pax01, pairs.builder));
            } else if let Some(pairs) = pax00.take() {
                size = pax_size(Key::SparseSize)?;
                if let Some(message) = pairs.error {
                    return Err(invalid(offset, message));
                }
                if pairs.pending.is_some() {
                    return Err(invalid(offset, "has GNU.sparse.offset without a size"));
                }
                if let Some(count) =
                    pax_number(Key::SparseNumblocks, local.local(Key::SparseNumblocks))?
                    && count != pairs.builder.count()
                {
                    return Err(invalid(offset, "has a sparse map shorter than it declares"));
                }
                map = Some((SparseFormat::Pax00, pairs.builder));
            }
            let sparse = match map {
                None => None,
                Some((format, builder)) => {
                    let content = stored_size
                        .checked_sub(map_bytes)
                        .ok_or_else(|| invalid(offset, "has a sparse map larger than its data"))?;
                    let built = builder
                        .finish(&self.maps, size, content)?
                        .map_err(|message| invalid(offset, message))?;
                    Some(Sparse {
                        format,
                        map: built.map,
                        segments: built.segments,
                        map_crc: built.crc,
                        map_bytes,
                    })
                }
            };
            // A PAX sparse map is GNU's, in PAX records; the archive stays
            // PAX. The old layout (`S`) is GNU's own header.
            if sparse.is_some()
                && let Some(real) = local.local(Key::SparseName)
            {
                name = real.to_vec();
                name_source = NameSource::SparseName;
                name_declared_utf8 = !binary;
            }

            Ok(Member {
                role: Role::Entry,
                header_offset: start,
                data_offset,
                stored_size,
                header_crc: 0,
                data_crc: None,
                typeflag,
                kind,
                format,
                name,
                name_source,
                name_declared_utf8,
                link,
                link_source,
                link_declared_utf8,
                size,
                mode: mode.map(|mode| (mode & 0o7777) as u32),
                uid,
                gid,
                uname,
                gname,
                mtime,
                atime,
                ctime,
                device,
                sparse,
                xattrs: std::mem::take(&mut local.xattrs),
                acls: std::mem::take(&mut local.acls),
                other_keys: std::mem::take(&mut local.other),
                records_crc: local.digest.clone().finalize(),
                globals_crc: globals.digest,
                global_at: globals.at,
                gnu,
                pax: local.any,
                pax_headers: local.headers,
                warnings,
                apple_double: None,
            })
        })();
        self.globals = globals;
        let mut member = result?;
        if typeflag_is_label(member.typeflag) {
            member.role = Role::Label;
        } else if member.kind == MemberKind::Directory && is_root(&member.name) {
            member.role = Role::Root;
        }
        // The end of the data must be addressable.
        member
            .data_offset
            .checked_add(padded(member.stored_size).ok_or_else(|| truncated(start))?)
            .ok_or_else(|| truncated(start))?;
        Ok(member)
    }

    /// The PAX 1.0 map: decimal numbers, one per line, padded to a block.
    /// Returns the map and the bytes it takes of the data.
    fn read_pax10_map(
        &mut self,
        input: &mut dyn TarInput,
        start: u64,
        stored_size: u64,
    ) -> Result<(MapBuilder, u64), ArchiveError> {
        let unreadable = || {
            ArchiveError::InvalidArchive(format!(
                "the sparse map of the member at byte {start} is unreadable"
            ))
        };
        let mut block = [0_u8; BLOCK_BYTES];
        let mut builder = MapBuilder::default();
        let mut pending: Option<u64> = None;
        let mut wanted: Option<u64> = None;
        let mut used = 0_u64;
        let mut current = Vec::new();
        loop {
            if wanted == Some(builder.count()) && pending.is_none() {
                return Ok((builder, used));
            }
            if used + BLOCK > stored_size {
                return Err(ArchiveError::InvalidArchive(format!(
                    "the sparse map of the member at byte {start} is longer than its data"
                )));
            }
            if input.read_full(&mut block)? != BLOCK_BYTES {
                return Err(truncated(start));
            }
            self.charge(BLOCK)?;
            used += BLOCK;
            for &byte in &block {
                if wanted == Some(builder.count()) && pending.is_none() {
                    break;
                }
                if byte != b'\n' {
                    if current.len() >= 20 {
                        return Err(unreadable());
                    }
                    current.push(byte);
                    continue;
                }
                let value = pax::number(&current).ok_or_else(unreadable)?;
                current.clear();
                if wanted.is_none() {
                    wanted = Some(value);
                } else if let Some(offset) = pending.take() {
                    builder
                        .push(&self.maps, offset, value)
                        .map_err(|message| invalid(start, message))?;
                } else {
                    pending = Some(value);
                }
            }
        }
    }
}

struct Extensions {
    local: Local,
    long_name: Option<Vec<u8>>,
    long_link: Option<Vec<u8>>,
}

/// Read the old GNU sparse entries of one area into `builder`. Returns
/// false at an empty entry, which ends the map.
fn old_gnu_entries(
    area: &[u8],
    offset: u64,
    builder: &mut MapBuilder,
    maps: &MapStore,
) -> Result<bool, ArchiveError> {
    for entry in area.as_chunks::<24>().0 {
        if entry[0] == 0 {
            return Ok(false);
        }
        let at = header::unsigned(&entry[..12])
            .map_err(|error| number_error(offset, "sparse offset", error))?
            .unwrap_or(0);
        let length = header::unsigned(&entry[12..])
            .map_err(|error| number_error(offset, "sparse size", error))?
            .unwrap_or(0);
        builder
            .push(maps, at, length)
            .map_err(|message| invalid(offset, message))?;
    }
    Ok(true)
}

fn typeflag_is_label(typeflag: u8) -> bool {
    typeflag == b'V'
}

/// `.` or `./` (any number of them): the folder the archive was made in.
fn is_root(name: &[u8]) -> bool {
    !name.is_empty()
        && name
            .split(|&byte| byte == b'/')
            .all(|component| component.is_empty() || component == b".")
}

/// Copy a member's logical content to `sink`, starting with `input` at the
/// content: stored bytes, and zeros for the holes of a sparse file, whose
/// map `maps` holds when it is large. Holes have no size limit; the input's
/// cancel check runs between pieces of every hole.
pub(super) fn copy_content(
    input: &mut dyn TarInput,
    member: &Member,
    maps: &MapStore,
    sink: &mut dyn FnMut(&[u8]) -> Result<(), ArchiveError>,
) -> Result<u64, ArchiveError> {
    copy_checked(input, member, maps, false, &mut |piece| match piece {
        Piece::Data(bytes) => sink(bytes),
        Piece::Hole(_) => Ok(()),
    })
}

/// A part of the content of a member with holes.
pub(in crate::archive) enum Piece<'a> {
    Data(&'a [u8]),
    /// So many zeros that the archive does not store.
    Hole(u64),
}

/// [`copy_content`] with each hole as one piece instead of its zeros.
pub(super) fn copy_pieces(
    input: &mut dyn TarInput,
    member: &Member,
    maps: &MapStore,
    sink: &mut dyn FnMut(Piece<'_>) -> Result<(), ArchiveError>,
) -> Result<u64, ArchiveError> {
    copy_checked(input, member, maps, true, sink)
}

fn copy_checked(
    input: &mut dyn TarInput,
    member: &Member,
    maps: &MapStore,
    whole_holes: bool,
    sink: &mut dyn FnMut(Piece<'_>) -> Result<(), ArchiveError>,
) -> Result<u64, ArchiveError> {
    let Some(listed) = member.data_crc.filter(|_| input.start_sum()) else {
        return copy_stored(input, member, maps, whole_holes, sink);
    };
    let size = copy_stored(input, member, maps, whole_holes, sink)?;
    let whole = input.position() == member.data_offset + member.stored_size;
    if input.sum() != Some(listed) && whole {
        return Err(ArchiveError::SourceChanged);
    }
    Ok(size)
}

fn copy_stored(
    input: &mut dyn TarInput,
    member: &Member,
    maps: &MapStore,
    whole_holes: bool,
    sink: &mut dyn FnMut(Piece<'_>) -> Result<(), ArchiveError>,
) -> Result<u64, ArchiveError> {
    // No larger than the stored bytes: a zeroed 64 KiB for each small
    // member costs more than reading it.
    let mut buffer = vec![0_u8; member.stored_size.clamp(1, 64 * 1024) as usize];
    let mut stored = |input: &mut dyn TarInput,
                      length: u64,
                      sink: &mut dyn FnMut(Piece<'_>) -> Result<(), ArchiveError>|
     -> Result<(), ArchiveError> {
        let mut left = length;
        while left > 0 {
            let step = left.min(buffer.len() as u64) as usize;
            let read = input.read(&mut buffer[..step])?;
            if read == 0 {
                return Err(truncated(member.header_offset));
            }
            sink(Piece::Data(&buffer[..read]))?;
            left -= read as u64;
        }
        Ok(())
    };
    let Some(sparse) = &member.sparse else {
        stored(input, member.stored_size, sink)?;
        return Ok(member.stored_size);
    };
    let zeros = vec![0_u8; 256 * 1024];
    let hole = |input: &mut dyn TarInput,
                length: u64,
                sink: &mut dyn FnMut(Piece<'_>) -> Result<(), ArchiveError>|
     -> Result<(), ArchiveError> {
        if whole_holes {
            input.check()?;
            return if length > 0 {
                sink(Piece::Hole(length))
            } else {
                Ok(())
            };
        }
        let mut left = length;
        while left > 0 {
            input.check()?;
            let step = left.min(zeros.len() as u64) as usize;
            sink(Piece::Data(&zeros[..step]))?;
            left -= step as u64;
        }
        Ok(())
    };
    let mut position = 0_u64;
    maps.for_each(&sparse.map, |offset, length| {
        hole(input, offset - position, sink)?;
        stored(input, length, sink)?;
        position = offset + length;
        Ok(())
    })?;
    hole(input, member.size - position, sink)?;
    Ok(member.size)
}

/// Where a damaged archive stops being readable.
#[derive(Clone, Debug)]
pub(super) struct Damage {
    /// The first byte of the member that could not be read: the end of
    /// the complete members.
    pub offset: u64,
    pub reason: String,
}

/// Every member of an archive, read in one pass.
#[derive(Debug)]
pub(super) struct Listing {
    pub members: MemberIndex,
    pub maps: MapStore,
    pub end: End,
    pub end_offset: u64,
    pub trailing_data: bool,
    pub has_pax_comments: bool,
    /// The archive is damaged after its complete members.
    pub damage: Option<Damage>,
    /// Whether the data of the complete members can be wrong too, because the
    /// compressed stream around them is damaged.
    pub doubt: bool,
}

/// The bytes of an AppleDouble header the listing reads first.
const HEADER_PEEK: u64 = 8;

/// Whether `member` is a plain regular file whose name's last component
/// starts with `._`: a candidate for macOS metadata.
pub(super) fn apple_double_name(member: &Member) -> bool {
    let leaf = member
        .name
        .rsplit(|&byte| byte == b'/')
        .next()
        .unwrap_or_default();
    member.role == Role::Entry
        && member.kind == MemberKind::File
        && member.sparse.is_none()
        && member.stored_size == member.size
        && leaf.len() > 2
        && leaf.starts_with(b"._")
}

/// How far a listing is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Listed {
    /// Bytes of the source file read: compressed bytes of a compressed TAR.
    pub source: u64,
    /// Bytes of the TAR passed: the decoded bytes of a compressed TAR.
    pub tar: u64,
    /// Members found.
    pub members: u64,
}

/// Where a listing reports how far it is.
pub(super) type ListProgress<'a> = &'a mut dyn FnMut(Listed);

/// A listing reports after a member once the source has advanced this many
/// bytes since the last report (one read of the decoder), or once it has
/// found [`REPORT_MEMBERS`] more members. The sink passes at most one
/// report every 100 ms, so these two only bound the number of calls.
const REPORT_EVERY: u64 = 64 * 1024;
const REPORT_MEMBERS: u64 = 1024;

/// Read every member, skipping their data. `to_end` reads the rest of the
/// input after the end marker too, to find trailing data, for inputs read
/// forward anyway.
///
/// A member's data is passed in the input's skip steps, with a report after
/// each, so that one huge member of a compressed TAR, decoded to be passed,
/// shows the source and the decoded bytes advancing and stops between steps
/// when canceled.
///
/// Damage, a header or a decoder failure, ends the listing with the members
/// read before it, as tar lists them, and records where and why. Damage
/// before the first member is an error: nothing says the file is a TAR.
pub(super) fn list(
    input: &mut dyn TarInput,
    budget: WalkBudget,
    to_end: bool,
    progress: ListProgress<'_>,
) -> Result<Listing, ArchiveError> {
    let mut walker = Walker::new(budget);
    let mut members = MemberIndex::new();
    let mut reported = (0_u64, 0_u64);
    let mut damage = None;
    loop {
        let start = input.position();
        let member = match walker.next(input) {
            Ok(Some(member)) => member,
            Ok(None) => break,
            Err(ArchiveError::InvalidArchive(reason)) if !members.is_empty() => {
                damage = Some(Damage {
                    offset: start,
                    reason,
                });
                break;
            }
            Err(error) => return Err(error),
        };
        let mut member = member;
        let end = member.end_offset();
        let mut left = end - input.position();
        // The padding does not count.
        let mut padding = 0;
        if input.start_sum() {
            let content_end = member.data_offset + member.stored_size;
            padding = end - content_end.max(input.position());
        }
        let complete = (|| {
            if apple_double_name(&member) && member.size < HEADER_PEEK {
                member.apple_double = Some(ListedAppleDouble::NoHeader);
            } else if apple_double_name(&member)
                && input.position() == member.data_offset
                && left >= HEADER_PEEK
            {
                let mut peek = [0_u8; HEADER_PEEK as usize];
                if input.read_full(&mut peek)? != peek.len() {
                    return Err(truncated(member.header_offset));
                }
                left -= HEADER_PEEK;
                member.apple_double = Some(if !apple_double::has_header(&peek) {
                    ListedAppleDouble::NoHeader
                } else if member.size > apple_double::MAX_BYTES {
                    ListedAppleDouble::TooLarge
                } else {
                    // The whole member, to check that it holds nothing
                    // but metadata.
                    let mut data = peek.to_vec();
                    let rest = member.size - HEADER_PEEK;
                    data.resize(
                        usize::try_from(member.size)
                            .map_err(|_| truncated(member.header_offset))?,
                        0,
                    );
                    if input.read_full(&mut data[peek.len()..])? as u64 != rest {
                        return Err(truncated(member.header_offset));
                    }
                    left -= rest;
                    match apple_double::parse(&data) {
                        Ok(metadata) => ListedAppleDouble::Metadata(metadata.summary()),
                        Err(reason) => ListedAppleDouble::NotMetadata(reason.to_owned()),
                    }
                });
            }
            while left > 0 {
                if left == padding {
                    member.data_crc = input.sum();
                    padding = 0;
                }
                let step = (left - padding).min(input.skip_step());
                if input.skip(step)? != step {
                    return Err(truncated(member.header_offset));
                }
                left -= step;
                if left > padding {
                    let at = input.source_position();
                    reported = (at, members.len() as u64);
                    progress(Listed {
                        source: at,
                        tar: input.position(),
                        members: members.len() as u64,
                    });
                }
            }
            if let Some(crc) = input.sum() {
                member.data_crc = Some(crc);
            }
            Ok(())
        })();
        match complete {
            Ok(()) => members.push(member)?,
            Err(ArchiveError::InvalidArchive(reason)) if !members.is_empty() => {
                damage = Some(Damage {
                    offset: member.header_offset,
                    reason,
                });
                break;
            }
            Err(error) => return Err(error),
        }
        let at = input.source_position();
        let found = members.len() as u64;
        if at.saturating_sub(reported.0) >= REPORT_EVERY
            || found.saturating_sub(reported.1) >= REPORT_MEMBERS
        {
            reported = (at, found);
            progress(Listed {
                source: at,
                tar: input.position(),
                members: found,
            });
        }
    }
    if to_end && damage.is_none() {
        match walker.scan_trailing(input) {
            Ok(()) => {}
            Err(ArchiveError::InvalidArchive(reason)) => {
                damage = Some(Damage {
                    offset: walker.end_offset,
                    reason,
                });
            }
            Err(error) => return Err(error),
        }
    }
    members.seal()?;
    progress(Listed {
        source: input.source_position(),
        tar: input.position(),
        members: members.len() as u64,
    });
    let (end, end_offset) = match &damage {
        Some(damage) if walker.end.is_none() => (End::Missing, damage.offset),
        _ => (walker.end.unwrap_or(End::Missing), walker.end_offset),
    };
    Ok(Listing {
        members,
        maps: walker.maps,
        end,
        end_offset,
        trailing_data: walker.trailing_data,
        has_pax_comments: walker.has_pax_comments,
        damage,
        doubt: false,
    })
}
