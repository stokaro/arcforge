//! LHA and LZH archives, read through libarchive (#76): how ArcForge
//! recognizes one, what it offers for it, and the small archive the
//! program check converts.

use crate::archive::lha::{FORMAT, LhaProvider, recognizes};
use crate::archive::registry::{ArchiveProvider, OpenedArchive, ProviderSource};
use crate::archive::{
    ArchiveCapability, ArchiveError, ArchiveLimits, ArchivePassword, CancellationToken,
    FilenamePolicy, ProviderDescriptor,
};

/// The optional reference adapter. Use a separate registry. It runs only
/// on an explicit request and is never a fallback for damaged archives.
pub struct HelperProvider;

impl ArchiveProvider for HelperProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        let mut descriptor = LhaProvider.descriptor();
        descriptor.id = super::PROVIDER.into();
        for variant in &mut descriptor.variants {
            variant
                .operations
                .retain(|op| *op != ArchiveCapability::Test);
        }
        descriptor
    }

    fn recognizes(&self, prefix: &[u8]) -> bool {
        recognizes(prefix)
    }

    fn recognized_format(&self, _name: &str, _prefix: &[u8]) -> Option<String> {
        Some(FORMAT.into())
    }

    fn open(
        &self,
        _source: ProviderSource,
        _policy: &FilenamePolicy,
        _limits: &ArchiveLimits,
        _cancel: &CancellationToken,
        _password: Option<&ArchivePassword>,
    ) -> Result<OpenedArchive, ArchiveError> {
        Err(ArchiveError::Unsupported(
            "an LHA archive opens through its helper's private copy, from a file or an entry"
                .into(),
        ))
    }
}

/// The file the program check expects back.
pub(crate) const PROBE_NAME: &str = "probe.txt";
pub(crate) const PROBE_DATA: &[u8] = b"ArcForge reads LHA through libarchive.\n";
/// The most the check writes or reads.
pub(crate) const PROBE_LIMIT: u64 = 64 * 1024;

/// A level-0 LHA archive with one stored file, as MS-DOS LHA writes it.
pub(crate) fn probe_archive() -> Vec<u8> {
    let name = PROBE_NAME.as_bytes();
    let length = u32::try_from(PROBE_DATA.len()).expect("the probe is small");
    let mut header = Vec::new();
    header.extend_from_slice(b"-lh0-");
    header.extend_from_slice(&length.to_le_bytes());
    header.extend_from_slice(&length.to_le_bytes());
    // 1 January 2000, midnight, as an MS-DOS time and date.
    header.extend_from_slice(&0u16.to_le_bytes());
    header.extend_from_slice(&((20u16 << 9) | (1 << 5) | 1).to_le_bytes());
    header.push(0x20);
    header.push(0);
    header.push(u8::try_from(name.len()).expect("the probe name is short"));
    header.extend_from_slice(name);
    header.extend_from_slice(&crc16(PROBE_DATA).to_le_bytes());
    let sum = header.iter().fold(0u8, |sum, &byte| sum.wrapping_add(byte));
    let mut archive = vec![
        u8::try_from(header.len()).expect("the header is short"),
        sum,
    ];
    archive.extend_from_slice(&header);
    archive.extend_from_slice(PROBE_DATA);
    archive.push(0);
    archive
}

/// CRC-16/ARC, the check LHA records for each member's data.
pub(crate) fn crc16(data: &[u8]) -> u16 {
    let mut crc: u16 = 0;
    for &byte in data {
        crc ^= u16::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xA001
            } else {
                crc >> 1
            };
        }
    }
    crc
}

/// What an LHA member header says about its data, which the TAR libarchive
/// writes does not carry.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Member {
    /// The method between the dashes, such as `lh5`; `None` for a folder.
    pub codec: Option<String>,
    /// The bytes of compressed data, without extended headers.
    pub packed: u64,
    /// The header level, 0 to 3.
    pub level: u8,
}

/// The members' headers from the start of `archive`, `length` bytes long,
/// up to the end marker or the end of the file. `None` when a header is
/// not one ArcForge reads, there are more than `most`, or a read fails:
/// the listing then shows no method and no packed size.
pub(crate) fn members(
    archive: &mut (impl std::io::Read + std::io::Seek),
    length: u64,
    most: usize,
) -> Option<Vec<Member>> {
    use std::io::SeekFrom;
    let mut found = Vec::new();
    let mut at = 0u64;
    while at < length {
        archive.seek(SeekFrom::Start(at)).ok()?;
        let mut header = [0u8; 28];
        let available = usize::try_from(length - at)
            .unwrap_or(usize::MAX)
            .min(header.len());
        archive.read_exact(&mut header[..available]).ok()?;
        if header[0] == 0 {
            break;
        }
        if available < 22 || !recognizes(&header[..available]) || found.len() == most {
            return None;
        }
        let compressed = u64::from(u32::from_le_bytes(header[7..11].try_into().ok()?));
        let (header_length, extended) = match header[20] {
            0 => (u64::from(header[0]) + 2, 0),
            1 => {
                let base = u64::from(header[0]) + 2;
                (base, level_one_extensions(archive, at + base, length)?)
            }
            2 => (
                u64::from(u16::from_le_bytes(header[0..2].try_into().ok()?)),
                0,
            ),
            3 if available >= 28 => (
                u64::from(u32::from_le_bytes(header[24..28].try_into().ok()?)),
                0,
            ),
            _ => return None,
        };
        let method = &header[3..6];
        found.push(Member {
            codec: (method != b"lhd").then(|| String::from_utf8_lossy(method).into_owned()),
            packed: compressed.checked_sub(extended)?,
            level: header[20],
        });
        at = at.checked_add(header_length)?.checked_add(compressed)?;
    }
    Some(found)
}

/// The bytes of a level-1 header's extended headers, which its compressed
/// size counts: each starts at `start` with its own two-byte size, and the
/// base header's last two bytes give the first one's.
fn level_one_extensions(
    archive: &mut (impl std::io::Read + std::io::Seek),
    start: u64,
    length: u64,
) -> Option<u64> {
    use std::io::SeekFrom;
    let mut size = [0u8; 2];
    archive.seek(SeekFrom::Start(start.checked_sub(2)?)).ok()?;
    archive.read_exact(&mut size).ok()?;
    let mut next = u64::from(u16::from_le_bytes(size));
    let (mut total, mut at) = (0u64, start);
    while next != 0 {
        total = total.checked_add(next)?;
        at = at.checked_add(next)?;
        if next < 3 || at > length {
            return None;
        }
        archive.seek(SeekFrom::Start(at - 2)).ok()?;
        archive.read_exact(&mut size).ok()?;
        next = u64::from(u16::from_le_bytes(size));
    }
    Some(total)
}
