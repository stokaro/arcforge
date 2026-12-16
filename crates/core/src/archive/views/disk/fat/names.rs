//! A live long name belongs to the single short record immediately
//! following it. Preserve its UTF-16LE bytes in logical name order.
use super::{ArchiveError, bad, le16};

#[derive(Default)]
pub(super) struct LongName {
    remaining: u8,
    checksum: u8,
    units: Vec<u16>,
}

impl LongName {
    pub fn pending(&self) -> bool {
        !self.units.is_empty()
    }

    pub fn push(&mut self, entry: &[u8]) -> Result<(), ArchiveError> {
        let id = entry[0] & !0x40;
        if !(1..=20).contains(&id) || entry[12] != 0 || le16(entry, 26) != 0 {
            return Err(bad("invalid FAT long name record"));
        }
        if entry[0] & 0x40 != 0 {
            if self.pending() {
                return Err(bad("overlapping long name records"));
            }
            self.remaining = id;
            self.checksum = entry[13];
            self.units.resize(usize::from(id) * 13, 0);
        }
        if id != self.remaining {
            return Err(bad("misordered FAT long name records"));
        }
        if entry[13] != self.checksum {
            return Err(bad("inconsistent FAT name checksum"));
        }
        self.remaining -= 1;
        let offset = usize::from(self.remaining) * 13;
        for (i, p) in [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30]
            .into_iter()
            .enumerate()
        {
            self.units[offset + i] = le16(entry, p) as u16;
        }
        Ok(())
    }

    pub fn finish(self, entry: &[u8]) -> Result<(String, Vec<u8>), ArchiveError> {
        if self.remaining != 0 {
            return Err(bad("incomplete FAT long name"));
        }
        if self.pending() {
            let sum = entry[..11]
                .iter()
                .fold(0u8, |s, b| s.rotate_right(1).wrapping_add(*b));
            if self.checksum != sum {
                return Err(bad("wrong FAT long name checksum"));
            }
            let n = self
                .units
                .iter()
                .position(|v| *v == 0)
                .unwrap_or(self.units.len());
            if n > 255
                || n + 13 <= self.units.len()
                || self.units[..n].contains(&0xffff)
                || self.units.iter().skip(n + 1).any(|&v| v != 0xffff)
            {
                return Err(bad("invalid FAT long name padding"));
            }
            let name = String::from_utf16(&self.units[..n])
                .map_err(|_| bad("invalid UTF-16 in FAT name"))?;
            let raw = self.units[..n]
                .iter()
                .flat_map(|u| u.to_le_bytes())
                .collect();
            Ok((name, raw))
        } else {
            // The volume does not declare the OEM code page. A long name
            // supplies the Unicode spelling even with an OEM short alias.
            if !entry[..11].is_ascii() {
                return Err(ArchiveError::Unsupported(
                    "ArcForge needs a Unicode long name for non-ASCII FAT short names.".into(),
                ));
            }
            let field = |raw: &[u8], bit: u8| {
                let name = std::str::from_utf8(raw)
                    .expect("ASCII")
                    .trim_end_matches(' ');
                if entry[12] & bit != 0 {
                    name.to_ascii_lowercase()
                } else {
                    name.to_owned()
                }
            };
            let mut s = field(&entry[..8], 8);
            let ext = field(&entry[8..11], 16);
            if s.is_empty() || s.contains(' ') || ext.contains(' ') {
                return Err(bad("invalid FAT short name"));
            }
            if !ext.is_empty() {
                s.push('.');
                s.push_str(&ext);
            }
            Ok((s, entry[..11].to_vec()))
        }
    }
}
