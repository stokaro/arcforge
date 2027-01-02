//! Single-segment UDIF version 4. Every allocated byte belongs to one
//! run and each sector has exactly one description. The end record does
//! not own data. A skip run advances only the logical address.
mod encrypted;
mod plist;
mod transfer;
use super::super::index::Piece;
use super::{ArchiveError, FormatDetail, Index, Mapping, Span, bad, be32, be64};
use crate::archive::ArchivePassword;
use crate::archive::stream::StreamFormat;
pub(in crate::archive::views) use encrypted::Unlocked;
use std::sync::Arc;

const SECTOR: u64 = 512;
const MAX_CHUNK: u64 = 8 << 20;
const MAX_XML: u64 = 8 << 20;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
enum Codec {
    Stored,
    Zlib,
    Bzip,
    Lzfse,
    Xz,
}

impl Codec {
    fn name(self) -> &'static str {
        match self {
            Self::Stored => "Stored",
            Self::Zlib => "zlib",
            Self::Bzip => "bzip2",
            Self::Lzfse => "LZFSE",
            Self::Xz => "XZ",
        }
    }
    fn stream(self) -> Option<StreamFormat> {
        match self {
            Self::Stored | Self::Lzfse => None,
            Self::Zlib => Some(StreamFormat::Zlib),
            Self::Bzip => Some(StreamFormat::Bzip2),
            Self::Xz => Some(StreamFormat::Xz),
        }
    }
}

#[derive(Debug)]
enum Run {
    Data {
        area: Span,
        length: u64,
        codec: Codec,
    },
    /// Sectors without data that read as zeros. The block checksum covers
    /// zero runs (`true`) but not free sectors.
    Skip(u64, bool),
    End(u32),
}

#[derive(Debug)]
pub(in crate::archive::views) struct Image {
    runs: Vec<Run>,
    compact: Arc<Mapping>,
    pub stored: u64,
    /// The CRC-32 of the whole data fork, when the image has one.
    checksum: Option<u32>,
}

impl Image {
    pub fn len(&self) -> u64 {
        self.compact.len
    }
    pub fn retained(&self) -> u64 {
        self.compact.retained() + (self.runs.capacity() * size_of::<Run>()) as u64
    }
}

fn checksum(bytes: &[u8], offset: usize) -> Result<u32, ArchiveError> {
    if be32(bytes, offset) != 2 || be32(bytes, offset + 4) != 32 {
        return Err(ArchiveError::Unsupported(
            "ArcForge needs a DMG with CRC-32 checksums.".into(),
        ));
    }
    Ok(be32(bytes, offset + 8) as u32)
}
fn sectors(count: u64) -> Result<u64, ArchiveError> {
    count
        .checked_mul(SECTOR)
        .ok_or_else(|| bad("DMG logical size overflow"))
}

struct Builder {
    /// The chunks must fill the data fork in order.
    ordered: bool,
    /// Each chunk's offset and length in the data fork.
    areas: Vec<(u64, u64)>,
    runs: Vec<Run>,
    map: Mapping,
    fork: Span,
    offset: u64,
    master: crc32fast::Hasher,
    codecs: std::collections::BTreeSet<Codec>,
}

impl Builder {
    fn add(&mut self, ix: &mut Index<'_>, map: &[u8]) -> Result<(), ArchiveError> {
        ix.check()?;
        if map.len() < 204 || &map[..4] != b"mish" || be32(map, 4) != 1 {
            return Err(bad("invalid DMG block table header"));
        }
        let count = be32(map, 200);
        if count < 2 || 204 + count * 40 != map.len() as u64 {
            return Err(bad("invalid DMG block table length"));
        }
        ix.retain(count * (size_of::<Run>() as u64 * 2))?;
        let start = sectors(be64(map, 8))?;
        let length = sectors(be64(map, 16))?;
        if length == 0 || start != self.map.len {
            return Err(bad("gap or overlap between DMG block tables"));
        }
        let base = be64(map, 24);
        let crc = checksum(map, 64)?;
        self.master.update(&crc.to_be_bytes());
        let mut logical = 0;
        for (i, b) in map[204..].as_chunks::<40>().0.iter().enumerate() {
            ix.check()?;
            let kind = be32(b, 0);
            let at = sectors(be64(b, 8))?;
            let len = sectors(be64(b, 16))?;
            let off = base
                .checked_add(be64(b, 24))
                .ok_or_else(|| bad("DMG chunk offset overflow"))?;
            let packed = be64(b, 32);
            if at != logical || len > length - logical || off > self.fork.len {
                return Err(bad("invalid DMG chunk range"));
            }
            if i as u64 + 1 == count {
                if kind != 0xffff_ffff || len != 0 || packed != 0 || at != length {
                    return Err(bad("invalid DMG end record"));
                }
                self.runs.push(Run::End(crc));
                continue;
            }
            if len == 0 {
                return Err(bad("empty DMG data run"));
            }
            logical += len;
            // Zeros (0) and free sectors (2) keep no data; both read as zeros.
            if kind == 0 || kind == 2 {
                if packed != 0 {
                    return Err(bad("data in skipped DMG sectors"));
                }
                self.map.hole(ix, len)?;
                self.runs.push(Run::Skip(len, kind == 0));
                continue;
            }
            let codec = match kind {
                1 if packed == len => Codec::Stored,
                1 => return Err(bad("wrong stored DMG length")),
                0x80000005 => Codec::Zlib,
                0x80000006 => Codec::Bzip,
                0x80000007 => Codec::Lzfse,
                0x80000008 => Codec::Xz,
                _ => {
                    return Err(ArchiveError::Unsupported(format!(
                        "DMG chunk type 0x{kind:08x} is not supported."
                    )));
                }
            };
            // With a checksum of the whole data fork, the chunks fill it in
            // order. Without one, as hdiutil create writes on macOS 27, they
            // may come in any order with unused bytes between them, but no
            // two may share a byte.
            if packed == 0 || (self.ordered && off != self.offset) {
                return Err(bad("gap or overlap in the DMG data fork"));
            }
            self.areas.push((off, packed));
            let area = self
                .fork
                .part(off, packed)
                .map_err(|_| bad("DMG chunk exceeds the data fork"))?;
            if codec != Codec::Stored && packed.max(len) > MAX_CHUNK {
                return Err(ArchiveError::Unsupported(
                    "Compressed DMG chunks over 8 MiB are not supported.".into(),
                ));
            }
            self.offset += packed;
            self.codecs.insert(codec);
            self.map.data(
                ix,
                Span {
                    at: self.map.stored,
                    len,
                },
            )?;
            self.runs.push(Run::Data {
                area,
                length: len,
                codec,
            });
        }
        Ok(())
    }
}

const DISK: &str = "Logical disk.img";

pub(super) fn is_encrypted(head: &[u8]) -> bool {
    head.starts_with(encrypted::MAGIC)
}

/// Whether the last sector of an image is the trailer of a DMG, and not data
/// that starts with the same letters.
pub(super) fn is_trailer(sector: &[u8]) -> bool {
    sector.len() >= 12
        && sector.starts_with(b"koly")
        && be32(sector, 4) == 4
        && be32(sector, 8) == SECTOR
}

pub(super) fn read(
    ix: &mut Index<'_>,
    image: Span,
    head: &[u8],
    password: Option<&ArchivePassword>,
) -> Result<(), ArchiveError> {
    if !is_encrypted(head) {
        return read_plain(ix, image);
    }
    let unlocked = encrypted::Volume::unlock(ix, image, password)?;
    ix.fact("Encryption", unlocked.volume.cipher());
    let image = ix.decrypt(unlocked);
    // An image that can be written has no trailer: it is the disk itself.
    let trailer = match image.len.checked_sub(SECTOR) {
        Some(at) => ix.read(image.part(at, 12)?)?,
        None => Vec::new(),
    };
    if is_trailer(&trailer) {
        return read_plain(ix, image);
    }
    if ix.read(image.part(0, image.len.min(4))?)? == b"sprs" {
        return Err(ArchiveError::Unsupported(
            "Sparse disk images are not supported.".into(),
        ));
    }
    let format = "DMG (read/write)";
    ix.fact("Disk format", format);
    ix.fact("Logical bytes", image.len.to_string());
    let mut disk = Mapping::with_sector(SECTOR);
    disk.data(ix, image)?;
    ix.add(
        DISK.into(),
        b"",
        0,
        vec![Piece::Disk(Arc::new(disk))],
        vec![FormatDetail::new("Disk format", format.into())],
    )?;
    Ok(())
}

fn read_plain(ix: &mut Index<'_>, image: Span) -> Result<(), ArchiveError> {
    let footer = image
        .len
        .checked_sub(512)
        .ok_or_else(|| bad("short DMG trailer"))?;
    let t = ix.read(image.part(footer, 512)?)?;
    if &t[..4] != b"koly" || be32(&t, 4) != 4 || be32(&t, 8) != 512 {
        return Err(bad("invalid DMG trailer"));
    }
    // An image of one segment is segment 1 of 1; hdiutil create on
    // macOS 27 writes 0 of 0 instead.
    if !matches!((be32(&t, 56), be32(&t, 60)), (1, 1) | (0, 0)) || be64(&t, 16) != 0 {
        return Err(ArchiveError::Unsupported(
            "ArcForge does not read a DMG in several segments.".into(),
        ));
    }
    if be32(&t, 12) != 1
        || be64(&t, 24) != 0
        || be64(&t, 40) != 0
        || be64(&t, 48) != 0
        || be64(&t, 296) != 0
        || be64(&t, 304) != 0
    {
        return Err(ArchiveError::Unsupported(
            "This DMG fork or trailer layout is not supported.".into(),
        ));
    }
    let fork = Span::whole(be64(&t, 32));
    let offset = be64(&t, 216);
    let len = be64(&t, 224);
    if fork.len > footer {
        return Err(bad("invalid DMG data fork length"));
    }
    if offset != fork.len || len == 0 || len > footer - offset {
        return Err(bad("invalid DMG resource location"));
    }
    if len > MAX_XML {
        return Err(ArchiveError::Unsupported(
            "DMG resource lists over 8 MiB are not supported.".into(),
        ));
    }
    let volume = sectors(be64(&t, 492))?;
    // hdiutil create on macOS 27 leaves the data fork's own checksum out;
    // each block table and the list of them keep theirs.
    let checksum_data = if be32(&t, 80) == 0 && be32(&t, 84) == 0 {
        None
    } else {
        Some(checksum(&t, 80)?)
    };
    let checksum_maps = checksum(&t, 352)?;
    let mut builder = Builder {
        ordered: checksum_data.is_some(),
        areas: Vec::new(),
        runs: Vec::new(),
        map: Mapping::with_sector(SECTOR),
        offset: 0,
        fork,
        master: crc32fast::Hasher::new(),
        codecs: Default::default(),
    };
    // XML, token scratch, the element stack and one binary map at a time.
    ix.with_scratch(len * 7 + 65536, |ix| {
        let xml = ix.read(image.part(offset, len)?)?;
        plist::maps(&xml, |table| builder.add(ix, table))
    })?;
    builder.areas.sort_unstable();
    if builder
        .areas
        .windows(2)
        .any(|pair| pair[0].0 + pair[0].1 > pair[1].0)
    {
        return Err(bad("gap or overlap in the DMG data fork"));
    }
    if builder.map.len != volume || volume == 0 || (builder.ordered && builder.offset != fork.len) {
        return Err(bad(
            "DMG logical size or data fork length disagrees with the block tables",
        ));
    }
    if builder.master.finalize() != checksum_maps {
        return Err(bad("DMG block checksum list mismatch"));
    }
    let codecs = builder
        .codecs
        .iter()
        .map(|codec| codec.name())
        .collect::<Vec<_>>()
        .join(", ");
    ix.fact("Disk format", "DMG (UDIF version 4)");
    ix.fact("Logical bytes", volume.to_string());
    ix.fact("Stored data bytes", fork.len.to_string());
    ix.fact("Compression", &codecs);
    let data = Image {
        runs: builder.runs,
        compact: Arc::new(builder.map),
        stored: fork.len,
        checksum: checksum_data,
    };
    ix.add(
        DISK.into(),
        b"",
        0,
        vec![Piece::Udif(Arc::new(data))],
        vec![
            FormatDetail::new("Disk format", "DMG (UDIF version 4)".into()),
            FormatDetail::new("Compression", codecs),
        ],
    )?;
    Ok(())
}
