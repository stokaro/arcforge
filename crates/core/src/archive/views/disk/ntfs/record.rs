//! FILE records and INDX blocks both replace each sector trailer with
//! a sequence number. Check every trailer before decoding any attribute.
use super::{ArchiveError, Data, Index, Runs, Shape, bad, le16, le32, le64};

pub(super) fn restore(bytes: &mut [u8], kind: &[u8; 4], min: usize) -> Result<usize, ArchiveError> {
    if bytes.len() < 512 || &bytes[..4] != kind || !bytes.len().is_multiple_of(512) {
        return Err(bad("invalid NTFS record signature"));
    }
    let off = le16(bytes, 4) as usize;
    let count = le16(bytes, 6) as usize;
    let end = off + 2 * count;
    if off < min || !off.is_multiple_of(2) || end > 510 || count != 1 + bytes.len() / 512 {
        return Err(bad("invalid NTFS update sequence bounds"));
    }
    let key = le16(bytes, off);
    for i in 1..count {
        let at = i * 512 - 2;
        if le16(bytes, at) != key {
            return Err(bad("NTFS update sequence mismatch"));
        }
        bytes.copy_within(off + 2 * i..off + 2 * i + 2, at);
    }
    Ok(end)
}

pub(super) struct Record {
    pub reference: u64,
    pub directory: bool,
    pub attrs: Vec<Attribute>,
}
pub(super) struct Attribute {
    pub kind: u64,
    name: String,
    pub data: Data,
}

impl Record {
    pub fn parse(
        ix: &mut Index<'_>,
        shape: &Shape,
        number: u64,
        mut bytes: Vec<u8>,
        system: bool,
    ) -> Result<Self, ArchiveError> {
        let reserved = restore(&mut bytes, b"FILE", 48)?;
        if le32(&bytes, 44) != number {
            return Err(bad("wrong NTFS record number"));
        }
        let seq = le16(&bytes, 16);
        let reference = (seq << 48) | number;
        let flags = le16(&bytes, 22);
        if flags & 1 == 0 || seq == 0 {
            return Err(bad("inactive NTFS record reference"));
        }
        if le64(&bytes, 32) != 0 {
            return Err(ArchiveError::Unsupported(
                "NTFS attribute lists use extension records.".into(),
            ));
        }
        if !system && le16(&bytes, 18) != 1 {
            return Err(ArchiveError::Unsupported(
                "Multiple NTFS hard links are unsupported.".into(),
            ));
        }
        let directory = flags & 2 != 0;
        if !system && flags & !3 != 0 {
            return Err(bad("unexpected NTFS record flags"));
        }
        let mut at = le16(&bytes, 20) as usize;
        let limit = le32(&bytes, 24) as usize;
        if le32(&bytes, 28) != shape.record
            || limit > bytes.len()
            || !limit.is_multiple_of(8)
            || at < reserved
            || !at.is_multiple_of(8)
        {
            return Err(bad("invalid NTFS attribute area"));
        }
        let source = &bytes[..limit];
        let mut attrs: Vec<Attribute> = Vec::new();
        loop {
            if at + 8 > limit {
                return Err(bad("missing NTFS attribute end"));
            }
            let kind = le32(source, at);
            if kind == 0xffff_ffff {
                break;
            }
            let n = le32(source, at + 4) as usize;
            if n < 24 || !n.is_multiple_of(8) || n > limit - at {
                return Err(bad("invalid NTFS attribute length"));
            }
            let a = Attribute::parse(ix, shape, number, &source[at..at + n], system)?;
            if attrs.iter().any(|b| a.kind == b.kind && a.name == b.name) {
                if kind == 0x30 {
                    return Err(ArchiveError::Unsupported(
                        "NTFS short aliases and multiple file links are unsupported.".into(),
                    ));
                }
                return Err(bad("duplicate NTFS attribute"));
            }
            attrs.push(a);
            at += n;
        }
        Ok(Self {
            reference,
            directory,
            attrs,
        })
    }
    pub fn get(&self, kind: u64, name: &str) -> Result<&Data, ArchiveError> {
        self.attrs
            .iter()
            .find(|f| f.kind == kind && f.name == name)
            .map(|f| &f.data)
            .ok_or_else(|| bad("missing NTFS attribute"))
    }
    pub fn take(&mut self, kind: u64, name: &str) -> Result<Data, ArchiveError> {
        let pos = self
            .attrs
            .iter()
            .position(|f| f.kind == kind && f.name == name)
            .ok_or_else(|| bad("missing NTFS attribute"))?;
        Ok(self.attrs.swap_remove(pos).data)
    }
}

impl Attribute {
    fn parse(
        ix: &mut Index<'_>,
        shape: &Shape,
        number: u64,
        a: &[u8],
        system: bool,
    ) -> Result<Self, ArchiveError> {
        let kind = le32(a, 0);
        let flags = le16(a, 12);
        if kind == 0x20 {
            return Err(ArchiveError::Unsupported(
                "An NTFS attribute list needs multiple records.".into(),
            ));
        }
        if kind == 0xc0 || flags & 0x4000 != 0 || flags & 0xff != 0 {
            let why = if kind == 0xc0 {
                "an NTFS reparse point"
            } else if flags & 0x4000 != 0 {
                "an encrypted NTFS stream"
            } else {
                "a compressed NTFS stream"
            };
            return Err(ArchiveError::Unsupported(format!(
                "This volume contains {why}."
            )));
        }
        if !system && kind == 0x80 && a[9] != 0 {
            return Err(ArchiveError::Unsupported(
                "Alternate NTFS data streams are unsupported.".into(),
            ));
        }
        let min = match a[8] {
            0 if flags == 0 => 24,
            1 if flags == 0 => 64,
            1 if flags == 0x8000 => 72,
            _ => return Err(bad("invalid NTFS attribute flags")),
        };
        if a.len() < min {
            return Err(bad("short NTFS attribute header"));
        }
        let body = le16(a, if a[8] == 0 { 20 } else { 32 }) as usize;
        if body < min || body > a.len() || !body.is_multiple_of(8) {
            return Err(bad("invalid NTFS attribute offset"));
        }
        let name = if a[9] != 0 {
            let at = le16(a, 10) as usize;
            let end = at + 2 * usize::from(a[9]);
            if at < min || !at.is_multiple_of(2) || end > body {
                return Err(bad("invalid NTFS attribute name offset"));
            }
            super::text(&a[at..end])?
        } else {
            String::new()
        };
        let data = if a[8] == 0 {
            let n = le32(a, 16) as usize;
            if n > a.len() - body {
                return Err(bad("invalid NTFS resident value length"));
            }
            Data::Inline(a[body..body + n].to_vec())
        } else {
            // The bad-cluster map uses holes even on an empty volume.
            Data::Mapped(Runs::decode(
                ix,
                shape,
                a,
                flags == 0x8000 || number == 8 && name == "$Bad",
            )?)
        };
        Ok(Self { kind, name, data })
    }
}
