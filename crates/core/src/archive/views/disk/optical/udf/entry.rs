//! UDF descriptor tags, file entries, allocation descriptors, file
//! identifiers and OSTA compressed Unicode names.
use super::super::super::super::index::{Piece, Span, bad, le16, le32, le64};
use super::super::{Kind, moment};
use super::{Index, Volume};
use crate::archive::ArchiveError;

/// Allocation extent descriptors chain; a loop is a corrupt image.
const CHAINS: usize = 4096;

#[derive(Clone, Copy)]
pub(super) struct Address {
    pub lbn: u64,
    pub map: u64,
}

pub(super) struct Entry {
    pub kind: u8,
    flags: u64,
    pub uid: u64,
    pub gid: u64,
    permissions: u64,
    size: u64,
    pub modified: Option<i64>,
    pub at: u64,
    area: Vec<u8>,
    map: u64,
}

impl Entry {
    pub fn read(ix: &mut Index<'_>, volume: &Volume, at: Address) -> Result<Self, ArchiveError> {
        let b = volume.descriptor(ix, at)?;
        let id = le16(&b, 0);
        if !matches!(id, 261 | 266) {
            return Err(bad("UDF file entry expected"));
        }
        tag(&b, id, Some(at.lbn))?;
        if le16(&b, 20) != 4 {
            return Err(ArchiveError::Unsupported(
                "ArcForge reads UDF entries recorded with ICB strategy 4.".into(),
            ));
        }
        let extended = id == 266;
        let (time, lengths) = if extended { (92, 208) } else { (84, 168) };
        let ea = le32(&b, lengths) as usize;
        let ad = le32(&b, lengths + 4) as usize;
        let base = lengths + 8;
        let area = b
            .get(base + ea..base + ea + ad)
            .ok_or_else(|| bad("UDF allocation descriptors outside their entry"))?
            .to_vec();
        Ok(Self {
            kind: b[27],
            flags: le16(&b, 34),
            uid: le32(&b, 36),
            gid: le32(&b, 40),
            permissions: le32(&b, 44),
            size: le64(&b, 56),
            modified: stamp(&b[time..time + 12]),
            at: volume.spans(at.map, at.lbn, 1)?[0].at,
            area,
            map: at.map,
        })
    }

    /// Recorded and unrecorded extents of the data, up to its length.
    pub fn pieces(&self, ix: &mut Index<'_>, volume: &Volume) -> Result<Vec<Piece>, ArchiveError> {
        if self.flags & 7 == 3 {
            let data = self
                .area
                .get(..self.size as usize)
                .filter(|_| self.size <= self.area.len() as u64)
                .ok_or_else(|| bad("UDF embedded data longer than its entry"))?;
            return Ok(if data.is_empty() {
                Vec::new()
            } else {
                vec![Piece::Ready(data.to_vec())]
            });
        }
        let mut out = Vec::new();
        let mut left = self.size;
        let mut area = self.area.clone();
        let mut chains = 0;
        let width = match self.flags & 7 {
            0 => 8,
            1 => 16,
            _ => {
                return Err(ArchiveError::Unsupported(
                    "ArcForge does not read UDF extended allocation descriptors.".into(),
                ));
            }
        };
        loop {
            let mut next = None;
            for d in area.chunks(width) {
                if left == 0 {
                    break;
                }
                if d.len() < width {
                    return Err(bad("truncated UDF allocation descriptor"));
                }
                let raw = le32(d, 0);
                let (kind, len) = (raw >> 30, raw & 0x3fff_ffff);
                if len == 0 {
                    break;
                }
                let at = Address {
                    lbn: le32(d, 4),
                    map: if width == 8 { self.map } else { le16(d, 8) },
                };
                let n = len.min(left);
                match kind {
                    3 => {
                        next = Some(at);
                        break;
                    }
                    0 => {
                        ix.retain(size_of::<Piece>() as u64)?;
                        for span in volume.spans(at.map, at.lbn, n)? {
                            merge(&mut out, span);
                        }
                    }
                    _ => out.push(Piece::Zero(n)),
                }
                left -= n;
            }
            let Some(at) = next.filter(|_| left > 0) else {
                break;
            };
            chains += 1;
            if chains > CHAINS {
                return Err(bad("looping UDF allocation extent chain"));
            }
            let b = volume.descriptor(ix, at)?;
            tag(&b, 258, Some(at.lbn))?;
            let n = le32(&b, 20) as usize;
            area = b
                .get(24..24 + n)
                .ok_or_else(|| bad("UDF allocation extent outside its block"))?
                .to_vec();
        }
        if left > 0 {
            return Err(bad("UDF allocation shorter than the file"));
        }
        Ok(out)
    }

    /// Where the data starts in the image, also when its end is missing.
    pub fn start(&self, volume: &Volume) -> Option<u64> {
        let (width, map) = match self.flags & 7 {
            0 => (8, self.map),
            1 => (16, le16(self.area.get(..16)?, 8)),
            _ => return None,
        };
        let first = self.area.get(..width)?;
        let recorded = le32(first, 0) >> 30 == 0;
        let place = volume.spans(map, le32(first, 4), 1).ok()?;
        place.first().filter(|_| recorded).map(|span| span.at)
    }

    /// Physical extents of a metadata file: byte length and block.
    pub fn extents(
        &self,
        ix: &mut Index<'_>,
        volume: &Volume,
    ) -> Result<Vec<(u64, u64)>, ArchiveError> {
        let start = volume.disk.at;
        let mut out = Vec::new();
        for piece in self.pieces(ix, volume)? {
            let Piece::Source(span) = piece else {
                return Err(bad("unrecorded UDF metadata extent"));
            };
            let Some(super::Map::Physical(p)) = volume.maps.get(self.map as usize) else {
                return Err(bad("UDF metadata file outside a physical partition"));
            };
            let base = start + volume.partitions[*p].start * volume.block;
            let offset = span.at - base;
            if !offset.is_multiple_of(volume.block) {
                return Err(bad("unaligned UDF metadata extent"));
            }
            out.push((span.len, offset / volume.block));
        }
        Ok(out)
    }

    /// The whole data in memory, for directories and links.
    pub fn data(
        &self,
        ix: &mut Index<'_>,
        volume: &Volume,
        limit: u64,
    ) -> Result<Vec<u8>, ArchiveError> {
        if self.size > limit {
            return Err(bad("UDF directory or link too long"));
        }
        let mut out = Vec::new();
        for piece in self.pieces(ix, volume)? {
            match piece {
                Piece::Source(span) => out.extend(ix.read(span)?),
                Piece::Ready(bytes) => out.extend(bytes),
                _ => return Err(bad("unrecorded UDF directory or link data")),
            }
        }
        Ok(out)
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn mode(&self, kind: Kind) -> u32 {
        let kind = match (kind, self.kind) {
            (Kind::Directory, _) => 0x4000,
            (Kind::Symlink, _) => 0xa000,
            (_, 6) => 0x6000,
            (_, 7) => 0x2000,
            (_, 9) => 0x1000,
            (_, 10) => 0xc000,
            _ => 0x8000,
        };
        let p = self.permissions;
        let rwx = ((p >> 10) & 7) << 6 | ((p >> 5) & 7) << 3 | (p & 7);
        let special = ((self.flags >> 6) & 1) << 11
            | ((self.flags >> 7) & 1) << 10
            | ((self.flags >> 8) & 1) << 9;
        kind | (rwx | special) as u32
    }
}

/// Neighboring recorded extents read as one span.
fn merge(out: &mut Vec<Piece>, span: Span) {
    if let Some(Piece::Source(last)) = out.last_mut()
        && last.end() == span.at
    {
        last.len += span.len;
        return;
    }
    out.push(Piece::Source(span));
}

pub(super) struct Identifier {
    pub name: Vec<u8>,
    pub icb: Address,
    pub directory: bool,
    pub hidden: bool,
}

/// The live file identifiers of a directory, without its parent entry, up to
/// the first one that is damaged.
pub(super) fn identifiers(data: &[u8], out: &mut Vec<Identifier>) -> Result<(), ArchiveError> {
    let mut i = 0;
    while i < data.len() {
        let d = &data[i..];
        if d.len() < 38 {
            return Err(bad("truncated UDF file identifier"));
        }
        let (chars, name, iu) = (d[18], usize::from(d[19]), le16(d, 36) as usize);
        let len = (38 + iu + name).next_multiple_of(4);
        let fid = d
            .get(..len.min(d.len()))
            .filter(|f| f.len() >= 38 + iu + name);
        let fid = fid.ok_or_else(|| bad("UDF file identifier outside its directory"))?;
        tag(fid, 257, None)?;
        i += len;
        if chars & 0b1100 != 0 {
            continue;
        }
        out.push(Identifier {
            name: fid[38 + iu..38 + iu + name].to_vec(),
            icb: Address {
                lbn: le32(fid, 24),
                map: le16(fid, 28),
            },
            directory: chars & 2 != 0,
            hidden: chars & 1 != 0,
        });
    }
    Ok(())
}

/// OSTA compressed Unicode: 8-bit or 16-bit code units after an ID byte. A
/// writer that cuts a name can leave half of a character.
pub(super) fn cs0(b: &[u8]) -> Result<String, ArchiveError> {
    let (&id, units) = b.split_first().ok_or_else(|| bad("empty UDF name"))?;
    match id {
        8 | 254 => Ok(units.iter().map(|&c| char::from(c)).collect()),
        16 | 255 => {
            let units = units.as_chunks::<2>().0.iter();
            Ok(char::decode_utf16(units.map(|&c| u16::from_be_bytes(c)))
                .map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER))
                .collect())
        }
        _ => Err(bad("invalid UDF name compression")),
    }
}

/// A fixed field whose last byte records the used length.
pub(super) fn dstring(b: &[u8]) -> Result<String, ArchiveError> {
    let used = usize::from(*b.last().unwrap_or(&0));
    if used == 0 {
        return Ok(String::new());
    }
    cs0(b
        .get(..used)
        .ok_or_else(|| bad("invalid UDF text length"))?)
}

/// A symbolic link's path components, joined with "/".
pub(super) fn link(data: &[u8]) -> Result<Vec<u8>, ArchiveError> {
    // hdiutil records the target as plain UTF-8 text. A component list
    // starts with a type from 1 to 5, which no path text starts with.
    if data.first().is_some_and(|t| !(1..=5).contains(t)) {
        return match std::str::from_utf8(data) {
            Ok(text) if !text.contains('\0') => Ok(data.to_vec()),
            _ => Err(bad("invalid UDF link component type")),
        };
    }
    let mut out = Vec::new();
    let mut c = data;
    while !c.is_empty() {
        let n = c.get(1).map(|&n| usize::from(n)).unwrap_or(usize::MAX);
        let text = c
            .get(4..4usize.saturating_add(n))
            .ok_or_else(|| bad("invalid UDF link component"))?;
        if !out.is_empty() && out != b"/" && c[0] != 1 && c[0] != 2 {
            out.push(b'/');
        }
        match c[0] {
            1 | 2 => {
                out.clear();
                out.push(b'/');
            }
            3 => out.extend_from_slice(b".."),
            4 => out.push(b'.'),
            5 => out.extend_from_slice(cs0(text)?.as_bytes()),
            _ => return Err(bad("invalid UDF link component type")),
        }
        c = &c[4 + n..];
    }
    if out.is_empty() {
        return Err(bad("empty UDF symbolic link"));
    }
    Ok(out)
}

/// ECMA-167 timestamp: type and zone, then year to microseconds.
fn stamp(t: &[u8]) -> Option<i64> {
    let zone = le16(t, 0);
    let minutes = ((zone << 4) as u16 as i16) >> 4;
    let offset = if zone >> 12 == 1 && minutes != -2047 {
        i64::from(minutes)
    } else {
        0
    };
    let year = le16(t, 2) as u16 as i16;
    moment(i64::from(year), t[4], t[5], t[6], t[7], t[8], offset)
}

/// The 16-byte descriptor tag: identifier, checksum, location and the
/// CRC of the descriptor body.
pub(super) fn tag(b: &[u8], id: u64, location: Option<u64>) -> Result<(), ArchiveError> {
    if b.len() < 16 {
        return Err(bad("truncated UDF descriptor"));
    }
    let sum = b[..16]
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != 4)
        .fold(0u8, |a, (_, &v)| a.wrapping_add(v));
    if sum != b[4] || le16(b, 0) != id || !matches!(le16(b, 2), 2 | 3) {
        return Err(bad("invalid UDF descriptor tag"));
    }
    let len = le16(b, 10) as usize;
    let body = b
        .get(16..16 + len)
        .ok_or_else(|| bad("UDF descriptor CRC outside its block"))?;
    if crc16(body) != le16(b, 8) {
        return Err(bad("UDF descriptor CRC mismatch"));
    }
    if location.is_some_and(|at| le32(b, 12) != at) {
        return Err(bad("UDF descriptor at the wrong location"));
    }
    Ok(())
}

const CRC16: [u16; 256] = {
    let mut table = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut r = (i as u16) << 8;
        let mut n = 0;
        while n < 8 {
            r = if r & 0x8000 != 0 {
                (r << 1) ^ 0x1021
            } else {
                r << 1
            };
            n += 1;
        }
        table[i] = r;
        i += 1;
    }
    table
};

/// CRC-16/XMODEM, the CCITT polynomial without reflection.
fn crc16(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(0u16, |c, &b| {
            (c << 8) ^ CRC16[usize::from((c >> 8) as u8 ^ b)]
        })
        .into()
}
