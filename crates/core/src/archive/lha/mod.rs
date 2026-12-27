//! LHA (LZH), and LArc and PMarc, which use its headers, over the same pinned
//! source used by the rest of the archive readers. A member can be checked in
//! isolation, including inside another archive. The built-in reader never
//! invokes a process or stages a TAR.
//!
//! Most members are one entry. MacLHA packs a file as MacBinary, so that
//! member gives the data fork and, beside it, `._name` with the rest.

use std::sync::{Arc, OnceLock};

use delharc::CompressionMethod;

use super::provider::BudgetReader;
use super::registry::{ArchivePlacement, ArchiveProvider, OpenedArchive, ProviderSource};
use super::self_extracting::{self, Format};
use super::source::{HostFile, ReadMeter, ReadSource, SidecarAccess, SourceSlice, SourceWindow};
use super::zip_metadata::policy::{EXTRACT_DEFAULT, RESTORE_TIMES_AND_PERMISSIONS};
use super::{
    ArchiveCapability, ArchiveError, ArchiveLimits, ArchivePassword, CancellationToken,
    FilenamePolicy, OpenProgressSink, ProviderDescriptor,
};
use super::{FormatCapabilities, MetadataOperation, MetadataPolicy};

mod lhark;
mod listing;
mod stream;
#[cfg(test)]
mod tests;

pub(crate) const PROVIDER: &str = "lha-rs";

pub(crate) const FORMAT: &str = "lha";
/// The methods the reader decodes, as the method field of a header names
/// them, with two exceptions. LHARK calls its own method `-lh7-`, and LArc's
/// `-lz4-` is stored data and not the LZ4 of other formats.
pub(crate) const METHODS: [&str; 14] = [
    "lh0", "lh1", "lh4", "lh5", "lh6", "lh7", "lhx", "lhark", "lzs", "larc-lz4", "lz5", "pm0",
    "pm1", "pm2",
];

/// What is compared when.
const CHECKS: [&str; 2] = [
    "Opening compares each header with its checksum, when it has one.",
    "Reading a file compares it with its CRC-16.",
];

const POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Extract,
    "Extract files with filesystem defaults. Restore times and safe permissions only when selected. Owners and groups are never applied.",
    &[EXTRACT_DEFAULT],
);

/// Whether `prefix` starts with a member header: the method between dashes at
/// offset 2 and the header level at offset 20. Levels 0 and 1 have a checksum
/// of the header, which must match when the prefix holds the header. Level 2
/// has one in an extended header. Without a checksum, the attribute byte must
/// have the 0x20 that levels 1 to 3 fix, as libarchive's own check wants.
/// Programs for the Amiga and the X68000 write other attributes there.
///
/// A method that LHA and LArc do not have, and every method of PMarc, needs
/// that checksum: the five bytes alone are too little to claim a file.
pub(crate) fn recognizes(prefix: &[u8]) -> bool {
    if prefix.len() < 22 || prefix[0] == 0 {
        return false;
    }
    let &[b'-', family, kind, version, b'-'] = &prefix[2..7] else {
        return false;
    };
    let level = prefix[20];
    let known = match (family, kind, version) {
        (b'l', b'h', b'0'..=b'7' | b'd' | b'x') | (b'l', b'z', b's' | b'4' | b'5') => true,
        (b'l', b'h', _) | (b'p', b'm', _) if version.is_ascii_alphanumeric() => false,
        _ => return false,
    };
    if level <= 1 {
        let size = usize::from(prefix[0]);
        if let Some(header) = prefix.get(2..2 + size) {
            let sum = header.iter().fold(0u8, |sum, &byte| sum.wrapping_add(byte));
            return sum == prefix[1];
        }
    }
    if level == 2 && level_2_checksum(prefix) {
        return true;
    }
    known && (level == 0 || (level <= 3 && prefix[19] == 0x20))
}

/// Whether `prefix` holds a whole header of level 2 that matches its CRC-16.
fn level_2_checksum(prefix: &[u8]) -> bool {
    let field = |at: usize| {
        let bytes = prefix.get(at..at + 2)?;
        Some(u16::from_le_bytes([bytes[0], bytes[1]]))
    };
    let Some(header) = field(0).and_then(|size| prefix.get(..usize::from(size))) else {
        return false;
    };
    // Each extended header ends with the size of the next one.
    let mut at = 24;
    while let Some(size @ 3..) = field(at) {
        if size >= 5 && prefix.get(at + 2) == Some(&0) {
            let mut crc = delharc::crc::Crc16::default();
            let crc_at = at + 3;
            return header.len() >= crc_at + 2 && {
                // The field itself counts as zero.
                crc.digest(&header[..crc_at]);
                crc.digest(&[0, 0]);
                crc.digest(&header[crc_at + 2..]);
                field(crc_at) == Some(crc.sum16())
            };
        }
        at += usize::from(size);
    }
    false
}

/// Where the member after the one in `header` starts, from the start of this
/// one. `None` for a level that is not known.
fn next_member(header: &[u8]) -> Option<u64> {
    let field = |at: usize, count: usize| {
        let bytes = header.get(at..at + count)?;
        Some(
            bytes
                .iter()
                .rev()
                .fold(0_u64, |value, &byte| value << 8 | u64::from(byte)),
        )
    };
    let size = match header.get(20)? {
        0 | 1 => u64::from(header[0]) + 2,
        2 => field(0, 2)?,
        3 => field(24, 4)?,
        _ => return None,
    };
    Some(size + field(7, 4)?)
}

/// Where the next member starts after one whose header names a method and does
/// not match its checksum, from the start of this one.
pub(super) fn after_damaged(bytes: &[u8]) -> Option<u64> {
    let named = matches!(
        bytes.get(2..7),
        Some([b'-', b'l' | b'p', b'h' | b'z' | b'm', _, b'-'])
    );
    named.then(|| next_member(bytes)).flatten()
}

/// Where the archive ends whose first bytes are `bytes`, which are at `at`
/// after a program, or `None` when none starts there. If the program ends
/// there (`sure`), one file and the start of what follows are enough.
pub(super) fn archive_end(
    reader: &mut BudgetReader,
    at: u64,
    bytes: &[u8],
    sure: bool,
) -> Result<Option<u64>, ArchiveError> {
    let mut held = [0; 512];
    let mut header = bytes;
    let mut at = at;
    // No more than this many headers are followed.
    for file in 0..1000 {
        if !recognizes(header) {
            // The mark at the end is a byte 0, and some programs leave it out.
            let end = match header.first() {
                None => Some(at),
                Some(0) => Some(at + 1),
                Some(_) => None,
            };
            return Ok(end.filter(|_| file > 0));
        }
        if sure && file > 0 {
            break;
        }
        let next = next_member(header).and_then(|next| at.checked_add(next));
        let Some((next, left)) =
            next.and_then(|next| Some((next, reader.len().checked_sub(next)?)))
        else {
            return Ok(None);
        };
        at = next;
        let count = left.min(held.len() as u64) as usize;
        reader.read_at(at, &mut held[..count])?;
        header = &held[..count];
    }
    Ok(Some(at))
}

pub(crate) struct LhaProvider;

impl ArchiveProvider for LhaProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: PROVIDER.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            variants: vec![FormatCapabilities {
                id: FORMAT.into(),
                label: "LHA archive".into(),
                extension: "lzh".into(),
                operations: vec![
                    ArchiveCapability::List,
                    ArchiveCapability::Info,
                    ArchiveCapability::Preview,
                    ArchiveCapability::Extract,
                    ArchiveCapability::Test,
                    ArchiveCapability::Hash,
                ],
                preview_compression: METHODS.map(String::from).to_vec(),
                extraction_compression: METHODS.map(String::from).to_vec(),
                write_compression: Vec::new(),
                write_encryption: Vec::new(),
                encrypted_content: false,
                encrypted_headers: false,
                multi_disk: false,
                solid_streams: false,
                metadata_policies: vec![POLICY, RESTORE_TIMES_AND_PERMISSIONS],
                write: false,
            }],
        }
    }

    fn recognizes(&self, prefix: &[u8]) -> bool {
        recognizes(prefix)
    }

    fn recognized_format(&self, _name: &str, _prefix: &[u8]) -> Option<String> {
        Some(FORMAT.into())
    }

    fn open_with_sidecars(
        &self,
        source: ProviderSource,
        placement: ArchivePlacement,
        _sidecars: Option<&SidecarAccess>,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<Option<OpenedArchive>, ArchiveError> {
        let ArchivePlacement::AfterProgram { start } = placement else {
            return self
                .open_with_progress(source, policy, limits, cancel, password, progress)
                .map(Some);
        };
        cancel.check()?;
        let meter = source.meter.clone();
        let host = Arc::new(HostFile::from_open(source.path, source.file, None, true)?);
        let found = self_extracting::archive(host, Format::Lha, start, &meter, limits, cancel)?;
        found
            .map(|(archive, start)| {
                listing::open(archive, start, &meter, policy, limits, cancel, progress)
            })
            .transpose()
    }

    fn reads_windows(&self) -> bool {
        true
    }
    fn meters_reads(&self) -> bool {
        true
    }
    fn reads_lent(&self) -> bool {
        true
    }

    fn open(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
    ) -> Result<OpenedArchive, ArchiveError> {
        self.open_with_progress(
            source,
            policy,
            limits,
            cancel,
            password,
            &OpenProgressSink::default(),
        )
    }

    fn open_with_progress(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        cancel.check()?;
        let host = HostFile::from_open(source.path, source.file, None, true)?;
        listing::open(
            Arc::new(host),
            0,
            &source.meter,
            policy,
            limits,
            cancel,
            progress,
        )
    }

    fn open_window(
        &self,
        source: ProviderSource,
        window: SourceWindow,
        meter: &ReadMeter,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        cancel.check()?;
        let host = HostFile::from_open(source.path, source.file, None, true)?;
        let slice = SourceSlice::new(Arc::new(host), window.start(), window.len())?;
        listing::open(Arc::new(slice), 0, meter, policy, limits, cancel, progress)
    }

    fn open_lent(
        &self,
        source: Arc<dyn ReadSource>,
        meter: &ReadMeter,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        listing::open(source, 0, meter, policy, limits, cancel, progress)
    }
}

#[derive(Debug)]
struct Session {
    source: Arc<dyn ReadSource>,
    members: Vec<Member>,
    /// One for each entry, in the same order.
    items: Vec<Item>,
    opened_read: u64,
    details: Vec<super::FormatDetail>,
    /// Where the list ended early, and why.
    damage: Option<String>,
}

/// One header and the packed data after it.
#[derive(Debug)]
struct Member {
    start: u64,
    /// The method field as stored, with its dashes.
    method: [u8; 5],
    codec: Codec,
    packed: u64,
    size: u64,
    crc: u16,
    level: u8,
    mode: Option<u32>,
    owner: Option<(u16, u16)>,
    /// What is wrong with the header, so that there is nothing to decode.
    problem: Option<&'static str>,
    /// What reading an `-lh7-` member has shown about its method.
    settled: OnceLock<Codec>,
}

/// What it takes to get a member's data.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Codec {
    /// A folder or a link: there is no data.
    Nothing,
    Known(CompressionMethod),
    /// The method LHARK writes as `-lh7-`. Until the data is read, a mark in
    /// the header is all that tells the two apart.
    Lhark,
    NotRead,
}

/// An entry: `head`, then `size` bytes of the member's data from `at` on.
/// Only the resource fork of a Mac file has a head, its AppleDouble header.
#[derive(Debug)]
struct Item {
    member: usize,
    head: Vec<u8>,
    at: u64,
    size: u64,
    comment: Option<Comment>,
    details: Vec<super::FormatDetail>,
}

#[derive(Clone, Debug)]
struct Comment {
    text: String,
    encoding: &'static str,
}

impl Item {
    fn len(&self) -> u64 {
        self.head.len() as u64 + self.size
    }
}

impl Codec {
    /// `None` when `method` is not a method field at all.
    fn new(method: &[u8; 5]) -> Option<Self> {
        let [b'-', name @ .., b'-'] = method else {
            return None;
        };
        if !name.iter().all(u8::is_ascii_alphanumeric) {
            return None;
        }
        Some(match CompressionMethod::try_from(method) {
            Ok(CompressionMethod::Lhd) => Self::Nothing,
            Ok(method) => Self::Known(method),
            Err(_) => Self::NotRead,
        })
    }

    /// The method that has the same name in a header.
    fn namesake(self) -> Option<Self> {
        const LH7: Codec = Codec::Known(CompressionMethod::Lh7);
        match self {
            LH7 => Some(Self::Lhark),
            Self::Lhark => Some(LH7),
            _ => None,
        }
    }

    /// What the decoder keeps of the data it has written. The two methods
    /// with one name have the same window.
    fn window(self) -> u64 {
        use CompressionMethod as M;
        const KIB: u64 = 1024;
        match self {
            Self::Lhark => lhark::WINDOW as u64,
            Self::Known(M::Lzs) => 2 * KIB,
            Self::Known(M::Lh1 | M::Lz5) => 4 * KIB,
            Self::Known(M::Lh4 | M::Lh5 | M::Pm2) => 8 * KIB,
            Self::Known(M::Pm1) => 16 * KIB,
            // LH6 uses 32 KiB distances, but delharc 0.8.0 implements
            // both methods with Lh7Decoder and its 64 KiB ring.
            Self::Known(M::Lh6 | M::Lh7) => 64 * KIB,
            Self::Known(M::Lhx) => 512 * KIB,
            Self::Known(_) | Self::Nothing | Self::NotRead => 0,
        }
    }
}

impl Member {
    /// The method as [`METHODS`] and the listing name it.
    fn codec_id(&self) -> String {
        match self.codec {
            Codec::Lhark => "lhark".into(),
            Codec::Known(CompressionMethod::Lz4) => "larc-lz4".into(),
            _ => String::from_utf8_lossy(&self.method[1..4]).into_owned(),
        }
    }

    fn unread(&self) -> Option<String> {
        (self.codec == Codec::NotRead).then(|| {
            format!(
                "This file is packed with the LHA method {}, which ArcForge does not read.",
                String::from_utf8_lossy(&self.method)
            )
        })
    }
}

fn invalid(message: impl std::fmt::Display) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("invalid LHA archive: {message}"))
}
