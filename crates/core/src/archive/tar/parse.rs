//! Reading TAR headers in archive order: USTAR, POSIX.1-2001 PAX, GNU and
//! V7 layouts, their extension records, and the sparse-file maps of GNU tar.
//!
//! The walker reads one member's header records at a time from a
//! [`TarInput`] and leaves the input at the member's content. It keeps no
//! data, only the fields of each member, and charges every extension record
//! and name it keeps to the caller's metadata budget before allocating it.

use crc32fast::Hasher;
use serde::{Deserialize, Serialize};

use super::super::ArchiveError;
use super::header::{
    self, BLOCK, BLOCK_BYTES, Block, HeaderFormat, NumberError, bytes, field, padded, text,
};
use super::index::MemberIndex;
use super::input::TarInput;
use super::pax::{self, PaxRecord, Timestamp};

/// The largest extension record kept: one PAX header or GNU long name.
pub(super) const MAX_EXTENSION_BYTES: u64 = 16 * 1024 * 1024;
/// What each kept member costs in the metadata budget besides its names
/// and records, for the fixed fields of its model.
const MEMBER_OVERHEAD: u64 = 256;
/// What one sparse segment costs in the metadata budget.
const SEGMENT_COST: u64 = 16;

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
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(super) enum Role {
    /// A listed entry.
    Entry,
    /// A PAX global header (`g`): its records apply to the members after it.
    Global(Vec<PaxRecord>),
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
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(super) struct Sparse {
    pub format: SparseFormat,
    /// `(offset, length)` in logical order, not overlapping.
    pub map: Vec<(u64, u64)>,
    /// Bytes of the map at the start of the data (PAX 1.0), padded.
    pub map_bytes: u64,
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
    pub xattrs: Vec<(String, usize)>,
    /// ACL record keys present.
    pub acls: Vec<String>,
    /// PAX keys this reader does not interpret, local and global. A rewrite
    /// copies them unchanged.
    pub other_keys: Vec<String>,
    /// The member uses GNU extensions: `L`/`K` records, base-256 numbers,
    /// a GNU header or sparse map.
    pub gnu: bool,
    /// The member has PAX records of its own.
    pub pax: bool,
    pub warnings: Vec<String>,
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
    /// The data ended at a header boundary without a zero block.
    Missing,
}

/// The limits a walk keeps to.
#[derive(Clone, Copy, Debug)]
pub(super) struct WalkBudget {
    pub max_metadata: u64,
    pub max_members: u64,
}

/// Reads members in order.
pub(super) struct Walker {
    globals: Vec<PaxRecord>,
    metadata_left: u64,
    members_left: u64,
    pub end: Option<End>,
    /// Where the end marker starts: the first byte after the last member.
    pub end_offset: u64,
    /// Non-zero bytes after the end marker.
    pub trailing_data: bool,
}

fn invalid(offset: u64, message: impl std::fmt::Display) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("the TAR header at byte {offset} {message}"))
}

fn truncated(offset: u64) -> ArchiveError {
    ArchiveError::InvalidArchive(format!(
        "the TAR data ends inside the member that starts at byte {offset}"
    ))
}

fn metadata_limit() -> ArchiveError {
    ArchiveError::LimitExceeded("TAR metadata bytes".into())
}

/// One member's sparse map stays within the extension record limit, so a
/// single member cannot fill memory even when the listing has no metadata
/// limit.
fn check_map_count(count: u64) -> Result<(), ArchiveError> {
    if count.saturating_mul(SEGMENT_COST) > MAX_EXTENSION_BYTES {
        return Err(ArchiveError::LimitExceeded(format!(
            "a TAR sparse map of more than {} segments",
            MAX_EXTENSION_BYTES / SEGMENT_COST
        )));
    }
    Ok(())
}

/// The value of `key`: the member's own record, unless its value is empty,
/// which deletes the key; then the global one.
fn value<'a>(local: &'a [PaxRecord], globals: &'a [PaxRecord], key: &str) -> Option<&'a [u8]> {
    match local.iter().rev().find(|record| record.key == key) {
        Some(record) if record.value.is_empty() => None,
        Some(record) => Some(&record.value),
        None => globals
            .iter()
            .rev()
            .find(|record| record.key == key)
            .map(|record| record.value.as_slice()),
    }
}

/// The member's own value only: keys that describe one member, which a
/// global header must not set for every member.
fn local_value<'a>(local: &'a [PaxRecord], key: &str) -> Option<&'a [u8]> {
    local
        .iter()
        .rev()
        .find(|record| record.key == key)
        .map(|record| record.value.as_slice())
        .filter(|value| !value.is_empty())
}

/// PAX keys whose meaning this reader applies to the member.
fn interpreted(key: &str) -> bool {
    matches!(
        key,
        "path"
            | "linkpath"
            | "size"
            | "mtime"
            | "atime"
            | "ctime"
            | "uid"
            | "gid"
            | "uname"
            | "gname"
            | "hdrcharset"
    ) || key.starts_with("GNU.sparse.")
}

pub(super) fn is_xattr(key: &str) -> Option<&str> {
    key.strip_prefix("SCHILY.xattr.")
        .or_else(|| key.strip_prefix("LIBARCHIVE.xattr."))
}

pub(super) fn is_acl(key: &str) -> bool {
    key.starts_with("SCHILY.acl.")
}

fn number_error(offset: u64, what: &str, error: NumberError) -> ArchiveError {
    match error {
        NumberError::Invalid => invalid(offset, format!("has an unreadable {what} field")),
        NumberError::Overflow => invalid(offset, format!("has a {what} field that is too large")),
    }
}

impl Walker {
    pub(super) fn new(budget: WalkBudget) -> Self {
        Self {
            globals: Vec::new(),
            metadata_left: budget.max_metadata,
            members_left: budget.max_members,
            end: None,
            end_offset: 0,
            trailing_data: false,
        }
    }

    fn charge(&mut self, bytes: u64) -> Result<(), ArchiveError> {
        self.metadata_left = self
            .metadata_left
            .checked_sub(bytes)
            .ok_or_else(metadata_limit)?;
        Ok(())
    }

    /// Read a block, adding it to `crc`. `None` at the end of the data;
    /// an error when it ends inside a block.
    fn block(
        input: &mut dyn TarInput,
        crc: &mut Hasher,
        start: u64,
    ) -> Result<Option<Block>, ArchiveError> {
        let mut block = [0; BLOCK_BYTES];
        match input.read_full(&mut block)? {
            0 => Ok(None),
            BLOCK_BYTES => {
                crc.update(&block);
                Ok(Some(block))
            }
            _ => Err(truncated(start)),
        }
    }

    /// Read an extension record's data, charged to the budget.
    fn extension(
        &mut self,
        input: &mut dyn TarInput,
        crc: &mut Hasher,
        size: u64,
        start: u64,
    ) -> Result<Vec<u8>, ArchiveError> {
        if size > MAX_EXTENSION_BYTES {
            return Err(ArchiveError::LimitExceeded(format!(
                "a TAR extension record of {size} bytes is larger than the limit of \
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
        let mut local: Vec<PaxRecord> = Vec::new();
        let mut has_local = false;
        let mut long_name: Option<Vec<u8>> = None;
        let mut long_link: Option<Vec<u8>> = None;
        loop {
            let offset = input.position();
            let Some(block) = Self::block(input, &mut crc, start)? else {
                if offset != start {
                    return Err(truncated(start));
                }
                self.finish(End::Missing, start);
                return Ok(None);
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
                    let data = self.extension(input, &mut crc, size, start)?;
                    let records = pax::parse(&data).map_err(|error| match error {
                        ArchiveError::InvalidArchive(message) => invalid(offset, message),
                        other => other,
                    })?;
                    local.extend(records);
                    has_local = true;
                }
                b'g' => {
                    let data = self.extension(input, &mut crc, size, start)?;
                    let records = pax::parse(&data).map_err(|error| match error {
                        ArchiveError::InvalidArchive(message) => invalid(offset, message),
                        other => other,
                    })?;
                    for record in &records {
                        self.globals.retain(|kept| kept.key != record.key);
                        if !record.value.is_empty() {
                            self.globals.push(record.clone());
                        }
                    }
                    if offset == start {
                        // A global header on its own is a member a rewrite
                        // keeps in place.
                        self.take_member()?;
                        let end = input.position();
                        return Ok(Some(self.global(
                            start,
                            end,
                            crc.finalize(),
                            &block,
                            records,
                        )));
                    }
                }
                b'L' => {
                    let mut data = self.extension(input, &mut crc, size, start)?;
                    let end = data
                        .iter()
                        .position(|&byte| byte == 0)
                        .unwrap_or(data.len());
                    data.truncate(end);
                    long_name = Some(data);
                }
                b'K' => {
                    let mut data = self.extension(input, &mut crc, size, start)?;
                    let end = data
                        .iter()
                        .position(|&byte| byte == 0)
                        .unwrap_or(data.len());
                    data.truncate(end);
                    long_link = Some(data);
                }
                _ => {
                    self.take_member()?;
                    let mut member = self.member(
                        input,
                        &mut crc,
                        start,
                        offset,
                        &block,
                        Extensions {
                            local: &local,
                            has_local,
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
                    if let Some(sparse) = &member.sparse
                        && sparse.format == SparseFormat::Pax10
                    {
                        // The map is part of the data; the input is now at
                        // the content.
                        debug_assert_eq!(input.position(), member.content_offset());
                    }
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
        &mut self,
        start: u64,
        end: u64,
        crc: u32,
        block: &Block,
        records: Vec<PaxRecord>,
    ) -> Member {
        let other_keys = records
            .iter()
            .filter(|record| !interpreted(&record.key))
            .map(|record| record.key.clone())
            .collect();
        Member {
            role: Role::Global(records),
            header_offset: start,
            data_offset: end,
            stored_size: 0,
            header_crc: crc,
            typeflag: b'g',
            kind: MemberKind::Other(b'g'),
            format: HeaderFormat::of(block),
            name: text(block, field::NAME).to_vec(),
            name_source: NameSource::Header,
            name_declared_utf8: false,
            link: Vec::new(),
            link_source: NameSource::Header,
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
            xattrs: Vec::new(),
            acls: Vec::new(),
            other_keys,
            gnu: false,
            pax: true,
            warnings: Vec::new(),
        }
    }

    #[allow(clippy::too_many_lines)]
    fn member(
        &mut self,
        input: &mut dyn TarInput,
        crc: &mut Hasher,
        start: u64,
        offset: u64,
        block: &Block,
        extensions: Extensions<'_>,
    ) -> Result<Member, ArchiveError> {
        let Extensions {
            local,
            has_local,
            long_name,
            long_link,
        } = extensions;
        let globals = std::mem::take(&mut self.globals);
        let result = (|| {
            let format = HeaderFormat::of(block);
            let typeflag = block[field::TYPEFLAG];
            let mut gnu = format == HeaderFormat::Gnu || long_name.is_some() || long_link.is_some();
            let mut warnings = Vec::new();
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
            let pax_number = |key: &str, local_only: bool| -> Result<Option<u64>, ArchiveError> {
                let found = if local_only {
                    local_value(local, key)
                } else {
                    value(local, &globals, key)
                };
                found
                    .map(|bytes| {
                        pax::number(bytes).ok_or_else(|| {
                            invalid(offset, format!("has an unreadable PAX {key} record"))
                        })
                    })
                    .transpose()
            };
            let pax_time = |key: &str| -> Result<Option<Timestamp>, ArchiveError> {
                value(local, &globals, key)
                    .map(|bytes| {
                        std::str::from_utf8(bytes)
                            .ok()
                            .and_then(Timestamp::parse)
                            .ok_or_else(|| {
                                invalid(offset, format!("has an unreadable PAX {key} record"))
                            })
                    })
                    .transpose()
            };

            let binary = value(local, &globals, "hdrcharset") == Some(b"BINARY".as_slice());
            for key in ["path", "linkpath", "size"] {
                if globals.iter().any(|record| record.key == key) {
                    warnings.push(format!(
                        "A PAX global header sets {key}, which describes one member; it is not applied."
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
                if let Some(path) = local_value(local, "path") {
                    (path.to_vec(), NameSource::Pax, !binary)
                } else if let Some(long) = long_name {
                    (long, NameSource::GnuLong, false)
                } else {
                    (header_name(), NameSource::Header, false)
                };
            let (link, link_source) = if let Some(path) = local_value(local, "linkpath") {
                (path.to_vec(), NameSource::Pax)
            } else if let Some(long) = long_link {
                (long, NameSource::GnuLong)
            } else {
                (text(block, field::LINKNAME).to_vec(), NameSource::Header)
            };

            let (header_size, base256_size) = number(field::SIZE, "size")?;
            gnu |= base256_size;
            let stored_size = match pax_number("size", true)? {
                Some(size) => size,
                None => header_size.unwrap_or(0),
            };
            let (mode, base_mode) = number(field::MODE, "mode")?;
            let (uid, base_uid) = number(field::UID, "uid")?;
            let (gid, base_gid) = number(field::GID, "gid")?;
            gnu |= base_mode || base_uid || base_gid;
            let uid = pax_number("uid", false)?.or(uid);
            let gid = pax_number("gid", false)?.or(gid);
            let mtime = match pax_time("mtime")? {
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
            let atime = pax_time("atime")?.or(gnu_atime);
            let ctime = pax_time("ctime")?.or(gnu_ctime);
            let owner_name = |key: &str, range| -> Vec<u8> {
                value(local, &globals, key).map_or_else(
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
            let uname = owner_name("uname", field::UNAME);
            let gname = owner_name("gname", field::GNAME);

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

            let mut xattrs = Vec::new();
            let mut acls = Vec::new();
            let mut other_keys = Vec::new();
            for record in local.iter().chain(globals.iter()) {
                if let Some(attribute) = is_xattr(&record.key) {
                    xattrs.push((attribute.to_owned(), record.value.len()));
                } else if is_acl(&record.key) {
                    acls.push(record.key.clone());
                } else if !interpreted(&record.key) && !other_keys.contains(&record.key) {
                    other_keys.push(record.key.clone());
                }
            }

            // Sparse maps.
            let mut size = stored_size;
            let mut sparse = None;
            let mut data_offset = input.position();
            if typeflag == b'S' {
                let mut map = Vec::new();
                let mut more = old_gnu_entries(
                    &block[field::GNU_SPARSE..field::GNU_SPARSE + 4 * 24],
                    offset,
                    &mut map,
                )? && block[field::GNU_IS_EXTENDED] != 0;
                while more {
                    let Some(extension) = Self::block(input, crc, start)? else {
                        return Err(truncated(start));
                    };
                    more = old_gnu_entries(&extension[..21 * 24], offset, &mut map)?
                        && extension[504] != 0;
                    check_map_count(map.len() as u64)?;
                    if (map.len() as u64).saturating_mul(SEGMENT_COST) > self.metadata_left {
                        return Err(metadata_limit());
                    }
                }
                self.charge(map.len() as u64 * SEGMENT_COST)?;
                let real = header::unsigned(bytes(block, field::GNU_REALSIZE))
                    .map_err(|error| number_error(offset, "real size", error))?
                    .unwrap_or(stored_size);
                size = real;
                data_offset = input.position();
                sparse = Some(Sparse {
                    format: SparseFormat::OldGnu,
                    map,
                    map_bytes: 0,
                });
            } else if let (Some(major), Some(minor)) = (
                local_value(local, "GNU.sparse.major"),
                local_value(local, "GNU.sparse.minor"),
            ) {
                if major != b"1" || minor != b"0" {
                    return Err(ArchiveError::Unsupported(format!(
                        "the member at byte {start} uses GNU sparse format {}.{}, which this \
                         reader does not know",
                        String::from_utf8_lossy(major),
                        String::from_utf8_lossy(minor)
                    )));
                }
                size = pax_number("GNU.sparse.realsize", true)?.ok_or_else(|| {
                    invalid(offset, "has a sparse map without GNU.sparse.realsize")
                })?;
                let (map, map_bytes) = self.read_pax10_map(input, start, stored_size)?;
                sparse = Some(Sparse {
                    format: SparseFormat::Pax10,
                    map,
                    map_bytes,
                });
            } else if let Some(map_text) = local_value(local, "GNU.sparse.map") {
                size = pax_number("GNU.sparse.size", true)?
                    .ok_or_else(|| invalid(offset, "has a sparse map without GNU.sparse.size"))?;
                let numbers = std::str::from_utf8(map_text)
                    .ok()
                    .and_then(|text| {
                        text.split(',')
                            .map(|item| pax::number(item.as_bytes()))
                            .collect::<Option<Vec<u64>>>()
                    })
                    .filter(|numbers| numbers.len() % 2 == 0)
                    .ok_or_else(|| invalid(offset, "has an unreadable GNU.sparse.map"))?;
                check_map_count(numbers.len() as u64 / 2)?;
                self.charge(numbers.len() as u64 / 2 * SEGMENT_COST)?;
                sparse = Some(Sparse {
                    format: SparseFormat::Pax01,
                    map: numbers.chunks(2).map(|pair| (pair[0], pair[1])).collect(),
                    map_bytes: 0,
                });
            } else if local.iter().any(|record| record.key == "GNU.sparse.offset") {
                size = pax_number("GNU.sparse.size", true)?
                    .ok_or_else(|| invalid(offset, "has a sparse map without GNU.sparse.size"))?;
                let mut map = Vec::new();
                let mut pending = None;
                for record in local {
                    match record.key.as_str() {
                        "GNU.sparse.offset" => {
                            pending = Some(pax::number(&record.value).ok_or_else(|| {
                                invalid(offset, "has an unreadable GNU.sparse.offset")
                            })?);
                        }
                        "GNU.sparse.numbytes" => {
                            let at = pending.take().ok_or_else(|| {
                                invalid(offset, "has GNU.sparse.numbytes without an offset")
                            })?;
                            let length = pax::number(&record.value).ok_or_else(|| {
                                invalid(offset, "has an unreadable GNU.sparse.numbytes")
                            })?;
                            map.push((at, length));
                        }
                        _ => {}
                    }
                }
                if pending.is_some() {
                    return Err(invalid(offset, "has GNU.sparse.offset without a size"));
                }
                if let Some(count) = pax_number("GNU.sparse.numblocks", true)?
                    && count != map.len() as u64
                {
                    return Err(invalid(offset, "has a sparse map shorter than it declares"));
                }
                sparse = Some(Sparse {
                    format: SparseFormat::Pax00,
                    map,
                    map_bytes: 0,
                });
            }
            // A PAX sparse map is GNU's, in PAX records; the archive stays
            // PAX. The old layout (`S`) is GNU's own header.
            if sparse.is_some()
                && let Some(real) = local_value(local, "GNU.sparse.name")
            {
                name = real.to_vec();
                name_source = NameSource::SparseName;
                name_declared_utf8 = !binary;
            }
            if let Some(sparse) = &sparse {
                check_map(sparse, size, stored_size).map_err(|message| invalid(offset, message))?;
            }

            Ok(Member {
                role: Role::Entry,
                header_offset: start,
                data_offset,
                stored_size,
                header_crc: 0,
                typeflag,
                kind,
                format,
                name,
                name_source,
                name_declared_utf8,
                link,
                link_source,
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
                xattrs,
                acls,
                other_keys,
                gnu,
                pax: has_local,
                warnings,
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
    fn read_pax10_map(
        &mut self,
        input: &mut dyn TarInput,
        start: u64,
        stored_size: u64,
    ) -> Result<(Vec<(u64, u64)>, u64), ArchiveError> {
        let mut text = Vec::new();
        let mut block = [0_u8; BLOCK_BYTES];
        let mut numbers: Vec<u64> = Vec::new();
        let mut wanted: Option<u64> = None;
        let mut used = 0_u64;
        let mut current = Vec::new();
        loop {
            if used + BLOCK > stored_size {
                return Err(ArchiveError::InvalidArchive(format!(
                    "the sparse map of the member at byte {start} is longer than its data"
                )));
            }
            if input.read_full(&mut block)? != BLOCK_BYTES {
                return Err(truncated(start));
            }
            used += BLOCK;
            text.clear();
            text.extend_from_slice(&block);
            for &byte in &text {
                if byte == b'\n' {
                    let value = pax::number(&current).ok_or_else(|| {
                        ArchiveError::InvalidArchive(format!(
                            "the sparse map of the member at byte {start} is unreadable"
                        ))
                    })?;
                    current.clear();
                    match wanted {
                        None => {
                            check_map_count(value)?;
                            let cost =
                                value.checked_mul(SEGMENT_COST).ok_or_else(metadata_limit)?;
                            self.charge(cost)?;
                            wanted = Some(value.checked_mul(2).ok_or_else(metadata_limit)?);
                        }
                        Some(_) => numbers.push(value),
                    }
                    if wanted == Some(numbers.len() as u64) {
                        let map = numbers.chunks(2).map(|pair| (pair[0], pair[1])).collect();
                        return Ok((map, used));
                    }
                } else {
                    if current.len() >= 20 {
                        return Err(ArchiveError::InvalidArchive(format!(
                            "the sparse map of the member at byte {start} is unreadable"
                        )));
                    }
                    current.push(byte);
                }
            }
        }
    }
}

struct Extensions<'a> {
    local: &'a [PaxRecord],
    has_local: bool,
    long_name: Option<Vec<u8>>,
    long_link: Option<Vec<u8>>,
}

/// Read the old GNU sparse entries of one area into `map`. Returns false
/// at an empty entry, which ends the map.
fn old_gnu_entries(
    area: &[u8],
    offset: u64,
    map: &mut Vec<(u64, u64)>,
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
        map.push((at, length));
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

/// A sparse map is usable when its segments are in order, do not overlap,
/// stay within the logical size, and add up to the stored content.
fn check_map(sparse: &Sparse, size: u64, stored_size: u64) -> Result<(), String> {
    let content = stored_size
        .checked_sub(sparse.map_bytes)
        .ok_or("has a sparse map larger than its data")?;
    let mut position = 0_u64;
    let mut total = 0_u64;
    for &(offset, length) in &sparse.map {
        if offset < position {
            return Err("has a sparse map whose segments overlap or are out of order".into());
        }
        position = offset
            .checked_add(length)
            .filter(|&end| end <= size)
            .ok_or("has a sparse segment beyond the file's size")?;
        total = total
            .checked_add(length)
            .ok_or("has a sparse map that is too large")?;
    }
    if total != content {
        return Err(format!(
            "has a sparse map of {total} bytes for {content} stored bytes"
        ));
    }
    Ok(())
}

/// Copy a member's logical content to `sink`, starting with `input` at the
/// content: stored bytes, and zeros for the holes of a sparse file.
pub(super) fn copy_content(
    input: &mut dyn TarInput,
    member: &Member,
    sink: &mut dyn FnMut(&[u8]) -> Result<(), ArchiveError>,
) -> Result<u64, ArchiveError> {
    let mut buffer = vec![0_u8; 64 * 1024];
    let mut stored = |input: &mut dyn TarInput,
                      length: u64,
                      sink: &mut dyn FnMut(&[u8]) -> Result<(), ArchiveError>|
     -> Result<(), ArchiveError> {
        let mut left = length;
        while left > 0 {
            let step = left.min(buffer.len() as u64) as usize;
            let read = input.read(&mut buffer[..step])?;
            if read == 0 {
                return Err(truncated(member.header_offset));
            }
            sink(&buffer[..read])?;
            left -= read as u64;
        }
        Ok(())
    };
    let Some(sparse) = &member.sparse else {
        stored(input, member.stored_size, sink)?;
        return Ok(member.stored_size);
    };
    let zeros = vec![0_u8; 64 * 1024];
    let hole = |length: u64,
                sink: &mut dyn FnMut(&[u8]) -> Result<(), ArchiveError>|
     -> Result<(), ArchiveError> {
        let mut left = length;
        while left > 0 {
            let step = left.min(zeros.len() as u64) as usize;
            sink(&zeros[..step])?;
            left -= step as u64;
        }
        Ok(())
    };
    let mut position = 0_u64;
    for &(offset, length) in &sparse.map {
        hole(offset - position, sink)?;
        stored(input, length, sink)?;
        position = offset + length;
    }
    hole(member.size - position, sink)?;
    Ok(member.size)
}

/// Every member of an archive, read in one pass.
#[derive(Debug)]
pub(super) struct Listing {
    pub members: MemberIndex,
    pub end: End,
    pub end_offset: u64,
    pub trailing_data: bool,
}

/// How far a listing is: source bytes read and members found.
pub(super) type ListProgress<'a> = &'a mut dyn FnMut(u64, u64);

/// How often a listing reports, in source bytes.
const REPORT_EVERY: u64 = 4 * 1024 * 1024;

/// Read every member, skipping their data. `to_end` reads the rest of the
/// input after the end marker too, to find trailing data, for inputs read
/// forward anyway.
pub(super) fn list(
    input: &mut dyn TarInput,
    budget: WalkBudget,
    to_end: bool,
    progress: ListProgress<'_>,
) -> Result<Listing, ArchiveError> {
    let mut walker = Walker::new(budget);
    let mut members = MemberIndex::new();
    let mut reported = 0_u64;
    while let Some(member) = walker.next(input)? {
        let end = member.end_offset();
        let left = end - input.position();
        if input.skip(left)? != left {
            return Err(truncated(member.header_offset));
        }
        members.push(member)?;
        let at = input.source_position();
        if at.saturating_sub(reported) >= REPORT_EVERY {
            reported = at;
            progress(at, members.len() as u64);
        }
    }
    if to_end {
        walker.scan_trailing(input)?;
    }
    members.seal()?;
    progress(input.source_position(), members.len() as u64);
    Ok(Listing {
        members,
        end: walker.end.unwrap_or(End::Missing),
        end_offset: walker.end_offset,
        trailing_data: walker.trailing_data,
    })
}
