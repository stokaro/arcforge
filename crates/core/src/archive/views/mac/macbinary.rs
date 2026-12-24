//! MacBinary: a 128-byte header, then the data fork and the resource fork,
//! each padded to 128 bytes, and an optional comment. Versions II and III
//! have a checksum over the header. Version I has none, so its header must
//! follow every rule of that version and both forks must fit the file.
//!
//! [`Header`] is the header on its own, for a reader that has the file as a
//! stream: MacLHA stores every file this way.
use super::super::index::{Index, Span};
use super::{Fork, MAX_NAME, MacFile, be16, be32, crc16, local_time, mac_roman, shown_name};
use crate::archive::{ArchiveError, FormatDetail, ModifiedTime};

const HEADER: u64 = 128;
/// The version byte that MacBinary III writes; II writes 129.
const VERSION_3: u8 = 130;
/// The most bytes a fork can have on classic Mac OS.
const MAX_FORK: u64 = i32::MAX as u64;

fn padded(length: u64) -> u64 {
    length.div_ceil(HEADER) * HEADER
}

/// The parts of the header that every version shares. macOS writes an empty
/// name for a name outside ASCII, so only the checksum decides about one.
fn plausible(header: &[u8]) -> bool {
    header.len() >= HEADER as usize
        && header[0] == 0
        && header[74] == 0
        && header[1] <= 63
        && be32(header, 83) <= MAX_FORK
        && be32(header, 87) <= MAX_FORK
}

/// Whether `prefix` starts with a header of version II or III.
pub(super) fn checked(prefix: &[u8]) -> bool {
    plausible(prefix)
        && prefix[122] > 128
        && be16(prefix, 124) == u64::from(crc16(0, &prefix[..124]))
}

/// Whether every byte that version I leaves unused is zero, and there is a
/// name.
fn first_version(prefix: &[u8]) -> bool {
    plausible(prefix)
        && prefix[1] != 0
        && prefix[82] == 0
        && prefix[99..128].iter().all(|&b| b == 0)
}

/// Where the forks of a version I file end, when `prefix` starts with a
/// header that follows all of that version's rules.
pub(super) fn first_version_end(prefix: &[u8]) -> Option<u64> {
    if !first_version(prefix) {
        return None;
    }
    let printable = |raw: &[u8]| raw.iter().all(|&b| b >= 0x20 && b != 0x7f);
    let name = &prefix[2..2 + usize::from(prefix[1])];
    let (kind, creator) = (&prefix[65..69], &prefix[69..73]);
    let (data, resource) = (be32(prefix, 83), be32(prefix, 87));
    let follows = printable(name)
        && printable(kind)
        && (creator == [0; 4] || printable(creator))
        && data + resource > 0;
    follows.then(|| {
        if resource == 0 {
            HEADER + data
        } else {
            HEADER + padded(data) + resource
        }
    })
}

/// What a header says about the file, and where the parts of the file are.
pub(in crate::archive) struct Header {
    version: &'static str,
    pub raw_name: Vec<u8>,
    /// Type, creator, flags, position and folder, then the extended part.
    pub finder_info: [u8; 32],
    pub data: Part,
    pub resource: Part,
    pub comment: Part,
    created: Option<String>,
    modified: (ModifiedTime, Option<String>),
    protected: bool,
}

/// `len` bytes at `at`. Nothing says that the file has them.
#[derive(Clone, Copy)]
pub(in crate::archive) struct Part {
    pub at: u64,
    pub len: u64,
}

impl Part {
    fn end(self) -> u64 {
        self.at + self.len
    }
}

impl Header {
    /// The number of bytes a header has.
    pub const LEN: usize = HEADER as usize;

    /// The header that `prefix` may start with. Nothing confirms one of
    /// version I, so the caller has to know the name or the length.
    pub fn find(prefix: &[u8]) -> Option<Self> {
        if checked(prefix) || first_version(prefix) {
            Self::parse(prefix).ok()
        } else {
            None
        }
    }

    /// `header` is one that [`checked`] or [`first_version`] accepts.
    fn parse(header: &[u8]) -> Result<Self, ArchiveError> {
        let checked = checked(header);
        if checked && header[123] > VERSION_3 {
            return Err(ArchiveError::Unsupported(
                "This file uses a newer version of MacBinary. ArcForge reads versions I to III."
                    .into(),
            ));
        }
        let third = checked && &header[102..106] == b"mBIN";
        let raw_name = header[2..2 + usize::from(header[1])].to_vec();
        debug_assert!(raw_name.len() as u64 <= MAX_NAME);
        let mut finder_info = [0; 32];
        finder_info[..9].copy_from_slice(&header[65..74]);
        finder_info[10..16].copy_from_slice(&header[75..81]);
        if checked {
            finder_info[9] = header[101];
        }
        if third {
            // The name's script and the extended Finder flags.
            finder_info[24..26].copy_from_slice(&header[106..108]);
        }
        let second_header = if checked { be16(header, 120) } else { 0 };
        let data = Part {
            at: HEADER + padded(second_header),
            len: be32(header, 83),
        };
        let resource = Part {
            at: data.at + padded(data.len),
            len: be32(header, 87),
        };
        Ok(Self {
            version: match (checked, third) {
                (false, _) => "MacBinary I",
                (true, false) => "MacBinary II",
                (true, true) => "MacBinary III",
            },
            raw_name,
            finder_info,
            data,
            resource,
            comment: Part {
                at: resource.at + padded(resource.len),
                len: if checked { be16(header, 99) } else { 0 },
            },
            created: local_time(be32(header, 91)).1,
            modified: local_time(be32(header, 95)),
            protected: header[81] & 1 != 0,
        })
    }

    /// Whether a file of `length` bytes is this header, both forks and
    /// nothing else. The last fork may lack its padding.
    pub fn fills(&self, length: u64) -> bool {
        let end = if self.resource.len == 0 {
            self.data.end()
        } else {
            self.resource.end()
        };
        self.comment.len == 0 && (length == end || length == padded(end))
    }

    /// What the header knows that the Finder information has no place for.
    pub fn details(&self) -> Vec<FormatDetail> {
        let mut details = Vec::new();
        if let Some(created) = &self.created {
            details.push(FormatDetail::new("Created", created.clone()));
        }
        if self.protected {
            details.push(FormatDetail::new("Protected", "Yes".into()));
        }
        details
    }
}

pub(super) fn read(
    ix: &mut Index<'_>,
    whole: Span,
    header: &[u8],
) -> Result<MacFile, ArchiveError> {
    let header = Header::parse(header)?;
    ix.fact("Envelope", header.version);
    let Header {
        data,
        resource,
        comment,
        ..
    } = header;
    let mut file = MacFile {
        name: Some(shown_name(mac_roman(&header.raw_name))),
        finder_info: header.finder_info,
        data: Some(Fork::stored(whole, data.at, data.len, "data fork")),
        resource: Some(Fork::stored(
            whole,
            resource.at,
            resource.len,
            "resource fork",
        )),
        details: header.details(),
        raw_name: header.raw_name,
        modified: Some(header.modified),
        ..MacFile::default()
    };
    if comment.len > 0 {
        match whole.part(comment.at, comment.len) {
            Ok(span) => {
                let text = mac_roman(&ix.read(span)?);
                file.detail("Comment", text);
            }
            Err(_) => ix
                .warnings
                .push("The file ends before its Finder comment.".into()),
        }
    }
    Ok(file)
}
