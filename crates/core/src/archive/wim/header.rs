//! The 208-byte header that starts every part of a WIM, and the 24-byte
//! records that say where a resource is.

use super::super::ArchiveError;
use super::codec::Codec;

pub(super) const HEADER_BYTES: u64 = 208;
pub(super) const MAGIC: &[u8; 8] = b"MSWIM\0\0\0";
/// The layout wimlib's `--pipable` writes, which no Windows tool reads.
const PIPABLE_MAGIC: &[u8; 8] = b"WLPWM\0\0\0";

/// The version of ordinary images, and the one of files with solid resources.
pub(super) const VERSION: u32 = 0x10d00;
const VERSION_SOLID: u32 = 0xe00;

pub(super) const FLAG_COMPRESSED: u32 = 0x2;
pub(super) const FLAG_READ_ONLY: u32 = 0x4;
pub(super) const FLAG_SPANNED: u32 = 0x8;
pub(super) const FLAG_RESOURCE_ONLY: u32 = 0x10;
const FLAG_METADATA_ONLY: u32 = 0x20;
pub(super) const FLAG_WRITE_IN_PROGRESS: u32 = 0x40;
pub(super) const FLAG_RP_FIX: u32 = 0x80;
pub(super) const FLAG_XPRESS: u32 = 0x2_0000;
pub(super) const FLAG_LZX: u32 = 0x4_0000;
const FLAG_LZMS: u32 = 0x8_0000;
const FLAG_XPRESS_HUFFMAN: u32 = 0x20_0000;

/// Whether `prefix` starts a WIM, a part of a split one, or an ESD.
pub(super) fn recognizes(prefix: &[u8]) -> bool {
    prefix.starts_with(MAGIC) || prefix.starts_with(PIPABLE_MAGIC)
}

pub(super) fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

pub(super) fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().expect("a four-byte field"))
}

pub(super) fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().expect("an eight-byte field"))
}

/// Where a resource is in its part, and its size before and after
/// compression.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct Resource {
    /// The bytes stored for the resource: 56 bits on disk.
    pub stored: u64,
    pub flags: u8,
    pub offset: u64,
    pub original: u64,
}

pub(super) const RESOURCE_BYTES: usize = 24;
pub(super) const MAX_STORED: u64 = (1 << 56) - 1;

impl Resource {
    pub(super) const METADATA: u8 = 0x2;
    pub(super) const COMPRESSED: u8 = 0x4;
    const SPANNED: u8 = 0x8;
    pub(super) const SOLID: u8 = 0x10;

    pub(super) fn parse(bytes: &[u8]) -> Self {
        let word = u64_at(bytes, 0);
        Self {
            stored: word & MAX_STORED,
            flags: (word >> 56) as u8,
            offset: u64_at(bytes, 8),
            original: u64_at(bytes, 16),
        }
    }

    #[expect(dead_code, reason = "a written image needs it")]
    pub(super) fn bytes(self) -> [u8; RESOURCE_BYTES] {
        let mut bytes = [0; RESOURCE_BYTES];
        let word = (self.stored & MAX_STORED) | u64::from(self.flags) << 56;
        bytes[..8].copy_from_slice(&word.to_le_bytes());
        bytes[8..16].copy_from_slice(&self.offset.to_le_bytes());
        bytes[16..].copy_from_slice(&self.original.to_le_bytes());
        bytes
    }

    pub(super) fn is_compressed(self) -> bool {
        self.flags & Self::COMPRESSED != 0
    }

    pub(super) fn is_metadata(self) -> bool {
        self.flags & Self::METADATA != 0
    }

    pub(super) fn is_solid(self) -> bool {
        self.flags & Self::SOLID != 0
    }

    pub(super) fn is_spanned(self) -> bool {
        self.flags & Self::SPANNED != 0
    }

    pub(super) fn is_empty(self) -> bool {
        self.stored == 0 && self.original == 0
    }

    pub(super) fn end(self) -> Option<u64> {
        self.offset.checked_add(self.stored)
    }
}

/// The header of one part.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Header {
    pub version: u32,
    pub flags: u32,
    pub codec: Codec,
    pub chunk: u32,
    pub guid: [u8; 16],
    pub part: u16,
    pub parts: u16,
    pub images: u32,
    pub blobs: Resource,
    pub xml: Resource,
    pub boot: Resource,
    pub boot_index: u32,
    pub integrity: Resource,
    /// The bytes as read: a rewrite keeps the fields it does not set.
    pub raw: [u8; HEADER_BYTES as usize],
}

impl Header {
    /// Read the header of the part messages call `name`.
    pub(super) fn parse(
        raw: &[u8; HEADER_BYTES as usize],
        name: &str,
    ) -> Result<Self, ArchiveError> {
        if raw.starts_with(PIPABLE_MAGIC) {
            return Err(ArchiveError::Unsupported(format!(
                "“{name}” is a pipable image, a layout of wimlib that Windows does not read either. “wimlib-imagex optimize --not-pipable” makes an ordinary image of it."
            )));
        }
        if !raw.starts_with(MAGIC) {
            return Err(ArchiveError::InvalidArchive(format!(
                "“{name}” does not start with the WIM signature"
            )));
        }
        let length = u32_at(raw, 8);
        let version = u32_at(raw, 12);
        if u64::from(length) != HEADER_BYTES || !matches!(version, VERSION | VERSION_SOLID) {
            return Err(ArchiveError::Unsupported(format!(
                "“{name}” has WIM version {}.{} with a header of {length} bytes. ArcForge reads version 1.13, and 0.14 with solid resources.",
                version >> 16,
                version >> 8 & 0xff
            )));
        }
        let flags = u32_at(raw, 16);
        let codec = if flags & FLAG_COMPRESSED == 0 {
            Codec::Stored
        } else {
            let mut named = [
                (FLAG_XPRESS | FLAG_XPRESS_HUFFMAN, Codec::Xpress),
                (FLAG_LZX, Codec::Lzx),
                (FLAG_LZMS, Codec::Lzms),
            ]
            .into_iter()
            .filter(|(flag, _)| flags & flag != 0)
            .map(|(_, codec)| codec);
            match (named.next(), named.next()) {
                (Some(codec), None) => codec,
                _ => {
                    return Err(ArchiveError::Unsupported(format!(
                        "“{name}” names no compression ArcForge knows (header flags {flags:#x})"
                    )));
                }
            }
        };
        let chunk = codec.chunk_size(u32_at(raw, 20))?;
        let (part, parts) = (u16_at(raw, 40), u16_at(raw, 42));
        if part == 0 || part > parts {
            return Err(ArchiveError::InvalidArchive(format!(
                "“{name}” says it is part {part} of {parts}"
            )));
        }
        Ok(Self {
            version,
            flags,
            codec,
            chunk,
            guid: raw[24..40].try_into().expect("sixteen bytes"),
            part,
            parts,
            images: u32_at(raw, 44),
            blobs: Resource::parse(&raw[48..72]),
            xml: Resource::parse(&raw[72..96]),
            boot: Resource::parse(&raw[96..120]),
            boot_index: u32_at(raw, 120),
            integrity: Resource::parse(&raw[124..148]),
            raw: *raw,
        })
    }

    /// The header with every field this writes set, and the rest as `raw`
    /// has it.
    #[expect(dead_code, reason = "a written image needs it")]
    pub(super) fn bytes(&self) -> [u8; HEADER_BYTES as usize] {
        let mut raw = self.raw;
        raw[..8].copy_from_slice(MAGIC);
        raw[8..12].copy_from_slice(&(HEADER_BYTES as u32).to_le_bytes());
        raw[12..16].copy_from_slice(&self.version.to_le_bytes());
        raw[16..20].copy_from_slice(&self.flags.to_le_bytes());
        if self.codec != Codec::Stored {
            raw[20..24].copy_from_slice(&self.chunk.to_le_bytes());
        }
        raw[24..40].copy_from_slice(&self.guid);
        raw[40..42].copy_from_slice(&self.part.to_le_bytes());
        raw[42..44].copy_from_slice(&self.parts.to_le_bytes());
        raw[44..48].copy_from_slice(&self.images.to_le_bytes());
        raw[48..72].copy_from_slice(&self.blobs.bytes());
        raw[72..96].copy_from_slice(&self.xml.bytes());
        raw[96..120].copy_from_slice(&self.boot.bytes());
        raw[120..124].copy_from_slice(&self.boot_index.to_le_bytes());
        raw[124..148].copy_from_slice(&self.integrity.bytes());
        raw
    }

    pub(super) fn has(&self, flag: u32) -> bool {
        self.flags & flag != 0
    }

    /// What the header says that a reader should show.
    pub(super) fn flag_names(&self) -> Vec<String> {
        [
            (FLAG_READ_ONLY, "Read-only"),
            (FLAG_SPANNED, "Split"),
            (FLAG_RESOURCE_ONLY, "Resources only"),
            (FLAG_METADATA_ONLY, "Metadata only"),
            (FLAG_WRITE_IN_PROGRESS, "Not closed after writing"),
            (FLAG_RP_FIX, "Links relative to the image"),
        ]
        .into_iter()
        .filter(|(flag, _)| self.has(*flag))
        .map(|(_, name)| name.to_owned())
        .collect()
    }
}
