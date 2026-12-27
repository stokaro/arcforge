//! System Use Sharing Protocol entries (IEEE P1281) and the Rock Ridge
//! entries (IEEE P1282) that ArcForge reads: POSIX names, modes, owners,
//! times, symbolic links, device numbers, deep-directory relocation and
//! zisofs compression. Sparse files are only recognized.
use super::super::super::index::{Index, Span, bad, le32, le64};
use super::super::filesystem::apart;
use super::moment;
use crate::archive::ArchiveError;

/// A record may chain to continuation areas; a loop is a corrupt image.
const CONTINUATIONS: usize = 64;

#[derive(Default)]
pub(super) struct Rock {
    pub name: Option<Vec<u8>>,
    pub owner: Option<(u32, u32, u32)>,
    pub modified: Option<i64>,
    pub link: Option<Vec<u8>>,
    pub device: Option<(u32, u32)>,
    pub child: Option<u64>,
    pub relocated: bool,
    /// The ".." record of a moved folder has the place of its real parent.
    pub parent: bool,
    pub sparse: bool,
    pub zisofs: Option<Zisofs>,
    /// An entry is wrong. What was read before it is there.
    pub damaged: bool,
    /// That entry is a part of the link.
    pub link_damaged: bool,
    link_open: bool,
    component_open: bool,
    name_open: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Zisofs {
    /// The method is zlib.
    pub known: bool,
    pub size: u64,
    pub header: u64,
    pub block: u64,
}

/// The system use area of a directory record, after the name and its pad.
pub(super) fn area(record: &[u8]) -> &[u8] {
    let n = usize::from(record[32]);
    let start = 33 + n + usize::from(n.is_multiple_of(2));
    record.get(start..).unwrap_or(&[])
}

/// The SP entry of a root "." record: SUSP is in use, with this many
/// bytes to skip at the start of every other system use area.
pub(super) fn sharing(record: &[u8]) -> Option<usize> {
    let a = area(record);
    (a.len() >= 7 && &a[..2] == b"SP" && a[2] >= 7 && a[4..6] == [0xbe, 0xef])
        .then(|| usize::from(a[6]))
}

/// How many bytes to skip when the mark for that is damaged: none, as in all
/// known images. `None` when nothing else in the record is an entry.
pub(super) fn traces(record: &[u8]) -> Option<usize> {
    let known: [(&[u8; 2], &[u8]); 4] = [
        (b"PX", &[36, 44]),
        (b"TF", &[26, 33, 47]),
        (b"RR", &[5]),
        (b"CE", &[28]),
    ];
    area(record)
        .windows(4)
        .any(|entry| {
            known.iter().any(|(name, lengths)| {
                entry.starts_with(*name) && lengths.contains(&entry[2]) && entry[3] == 1
            })
        })
        .then_some(0)
}

impl Rock {
    /// Read the entries of a record. An error that belongs to one of them is
    /// noted, and the ones before it are kept.
    pub fn parse(
        ix: &mut Index<'_>,
        volume: Span,
        block: u64,
        base: u64,
        record: &[u8],
        skip: usize,
    ) -> Result<Self, ArchiveError> {
        let mut rock = Self::default();
        let done = apart(rock.areas(ix, volume, block, base, record, skip))?;
        rock.damaged = done.is_err();
        rock.link_damaged |= rock.link_open;
        Ok(rock)
    }

    fn areas(
        &mut self,
        ix: &mut Index<'_>,
        volume: Span,
        block: u64,
        base: u64,
        record: &[u8],
        skip: usize,
    ) -> Result<(), ArchiveError> {
        let mut bytes = area(record).get(skip..).unwrap_or(&[]).to_vec();
        let mut hops = 0;
        loop {
            let next = self.entries(&bytes)?;
            let Some((at, offset, len)) = next else {
                break;
            };
            hops += 1;
            if hops > CONTINUATIONS || offset >= block || len > block - offset || len == 0 {
                return Err(bad("invalid or looping SUSP continuation area"));
            }
            let start = at
                .checked_sub(base)
                .ok_or_else(|| bad("SUSP continuation area before its track"))?
                .checked_mul(block)
                .and_then(|n| n.checked_add(offset))
                .ok_or_else(|| bad("SUSP continuation offset overflow"))?;
            bytes = ix.read(volume.part(start, len)?)?;
        }
        if self.link_open || self.name_open {
            return Err(bad("incomplete Rock Ridge name or link"));
        }
        Ok(())
    }

    /// Read one area; return the continuation area it points to.
    fn entries(&mut self, mut a: &[u8]) -> Result<Option<(u64, u64, u64)>, ArchiveError> {
        let mut next = None;
        loop {
            // macOS puts a zero byte behind an entry of an odd length.
            let pad = a.iter().take_while(|byte| **byte == 0).count();
            a = &a[pad..];
            if a.len() < 4 {
                break;
            }
            let len = usize::from(a[2]);
            if len < 4 || len > a.len() {
                self.link_damaged |= a.starts_with(b"SL");
                return Err(bad("invalid SUSP entry length"));
            }
            let (entry, rest) = a.split_at(len);
            a = rest;
            let d = &entry[4..];
            match &entry[..2] {
                b"ST" => break,
                b"CE" if d.len() >= 24 => {
                    next = Some((le32(d, 0), le32(d, 8), le32(d, 16)));
                }
                b"PX" if d.len() >= 32 => {
                    self.owner = Some((le32(d, 0) as u32, le32(d, 16) as u32, le32(d, 24) as u32));
                }
                b"PN" if d.len() >= 16 => {
                    self.device = Some((le32(d, 0) as u32, le32(d, 8) as u32))
                }
                b"NM" if !d.is_empty() => {
                    let flags = d[0];
                    if flags & 0b110 == 0 {
                        self.name.get_or_insert_default().extend_from_slice(&d[1..]);
                    }
                    self.name_open = flags & 1 != 0;
                }
                b"SL" if !d.is_empty() => {
                    let done = self.symbolic(d);
                    self.link_damaged |= done.is_err();
                    done?;
                }
                b"TF" if !d.is_empty() => self.times(d),
                b"CL" if d.len() >= 8 => self.child = Some(le32(d, 0)),
                b"RE" => self.relocated = true,
                b"PL" => self.parent = true,
                // The second version of zisofs has other methods, and sizes of
                // 64 bits.
                b"ZF" | b"Z2" if d.len() >= 12 => {
                    let wide = entry[3] == 2;
                    self.zisofs = Some(Zisofs {
                        known: matches!(&d[..2], b"pz" | b"PZ"),
                        header: u64::from(d[2]) * 4,
                        block: 1 << d[3].min(30),
                        size: if wide { le64(d, 4) } else { le32(d, 4) },
                    });
                }
                b"SF" => self.sparse = true,
                _ => {}
            }
        }
        Ok(next)
    }

    fn symbolic(&mut self, d: &[u8]) -> Result<(), ArchiveError> {
        let target = self.link.get_or_insert_default();
        let mut c = &d[1..];
        while !c.is_empty() {
            if c.len() < 2 || usize::from(c[1]) + 2 > c.len() {
                return Err(bad("invalid Rock Ridge link component"));
            }
            let (flags, n) = (c[0], usize::from(c[1]));
            let text = &c[2..2 + n];
            if !self.component_open && !target.is_empty() && target != b"/" {
                target.push(b'/');
            }
            match flags & 0b1110 {
                0 => target.extend_from_slice(text),
                2 => target.push(b'.'),
                4 => target.extend_from_slice(b".."),
                8 => {
                    target.clear();
                    target.push(b'/');
                }
                _ => return Err(bad("invalid Rock Ridge link component flags")),
            }
            self.component_open = flags & 1 != 0;
            c = &c[2 + n..];
        }
        if target.len() as u64 > super::LINK_LIMIT {
            return Err(bad("Rock Ridge link target too long"));
        }
        self.link_open = d[0] & 1 != 0;
        Ok(())
    }

    fn times(&mut self, d: &[u8]) {
        let flags = d[0];
        if flags & 2 == 0 {
            return;
        }
        let size = if flags & 0x80 != 0 { 17 } else { 7 };
        let at = 1 + size * usize::from(flags & 1);
        if let Some(t) = d.get(at..at + size) {
            self.modified = if size == 7 { short(t) } else { long(t) };
        }
    }
}

/// The seven-byte directory record date.
pub(super) fn short(t: &[u8]) -> Option<i64> {
    let offset = i64::from(t[6] as i8) * 15;
    moment(1900 + i64::from(t[0]), t[1], t[2], t[3], t[4], t[5], offset)
}

/// The seventeen-character volume descriptor date, with its zone byte.
pub(super) fn long(t: &[u8]) -> Option<i64> {
    let digits = std::str::from_utf8(&t[..16]).ok()?;
    if !digits.bytes().all(|b| b.is_ascii_digit()) || digits.bytes().all(|b| b == b'0') {
        return None;
    }
    let n = |r: std::ops::Range<usize>| digits[r].parse::<u16>().ok();
    let year = i64::from(n(0..4)?);
    let field = |r| n(r).and_then(|v| u8::try_from(v).ok());
    moment(
        year,
        field(4..6)?,
        field(6..8)?,
        field(8..10)?,
        field(10..12)?,
        field(12..14)?,
        i64::from(t[16] as i8) * 15,
    )
}
