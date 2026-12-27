//! Names of FAT folders. A long name belongs to the short record right after
//! it, and its UTF-16LE bytes are kept. A short name is in the code page of the
//! computer that wrote it, which the volume does not say.
use super::le16;
use crate::archive::views::names::Shape;

#[derive(Default)]
pub(super) struct LongName {
    remaining: u8,
    checksum: u8,
    units: Vec<u16>,
    broken: bool,
}

/// A long name that belongs to its file.
pub(super) struct Name {
    pub text: String,
    pub raw: Vec<u8>,
    /// All of it is UTF-16.
    pub whole: bool,
}

impl LongName {
    pub fn pending(&self) -> bool {
        self.broken || !self.units.is_empty()
    }

    pub fn push(&mut self, entry: &[u8; 32]) {
        let id = entry[0] & !0x40;
        if entry[0] & 0x40 != 0 && (1..=20).contains(&id) {
            *self = Self {
                remaining: id,
                checksum: entry[13],
                units: vec![0; usize::from(id) * 13],
                broken: false,
            };
        }
        if id == 0 || id != self.remaining || entry[13] != self.checksum {
            self.broken = true;
            return;
        }
        self.remaining -= 1;
        let offset = usize::from(self.remaining) * 13;
        for (i, p) in [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30]
            .into_iter()
            .enumerate()
        {
            self.units[offset + i] = le16(entry, p) as u16;
        }
    }

    /// The long name of the file with the short record `entry`. A program that
    /// knows only short names leaves the long name of a file that it removed or
    /// renamed, and that name belongs to no file.
    pub fn finish(self, entry: &[u8; 32]) -> Option<Name> {
        let sum = entry[..11]
            .iter()
            .fold(0u8, |s, b| s.rotate_right(1).wrapping_add(*b));
        if self.broken || self.remaining != 0 || self.checksum != sum {
            return None;
        }
        let end = self.units.iter().position(|unit| *unit == 0);
        let units = &self.units[..end.unwrap_or(self.units.len())];
        if units.is_empty() {
            return None;
        }
        let whole = char::decode_utf16(units.iter().copied()).all(|unit| unit.is_ok());
        Some(Name {
            text: String::from_utf16_lossy(units),
            raw: units.iter().flat_map(|unit| unit.to_le_bytes()).collect(),
            whole,
        })
    }
}

/// Whether the eleven bytes can be a short name. Small letters and some signs
/// are not allowed there, and programs write them all the same.
pub(super) fn is_possible(name: &[u8]) -> bool {
    let sound = |byte: &u8| !matches!(byte, 0..=0x1f | 0x7f) && !b"\"*./:<>?\\|".contains(byte);
    matches!(name, [first, rest @ ..] if (*first == 5 || sound(first)) && rest.iter().all(sound))
}

/// The short name of a record as one name, and what Windows makes of its text:
/// two flags say that the name or its extension is in small letters.
pub(super) fn short(entry: &[u8; 32]) -> (Vec<u8>, Shape) {
    let field = |raw: &[u8]| {
        let end = raw.iter().rposition(|byte| !matches!(byte, 0 | b' '));
        raw[..end.map_or(0, |end| end + 1)].to_vec()
    };
    let mut name = field(&entry[..8]);
    // 0xE5 would mark a record that is not used.
    if let Some(first @ 5) = name.first_mut() {
        *first = 0xe5;
    }
    let extension = field(&entry[8..11]);
    if !extension.is_empty() {
        name.push(b'.');
        name.extend(extension);
    }
    let shape: Shape = match entry[12] & 0x18 {
        0 => str::to_owned,
        8 => |text| match text.rsplit_once('.') {
            Some((name, extension)) => format!("{}.{extension}", name.to_lowercase()),
            None => text.to_lowercase(),
        },
        16 => |text| match text.rsplit_once('.') {
            Some((name, extension)) => format!("{name}.{}", extension.to_lowercase()),
            None => text.to_owned(),
        },
        _ => str::to_lowercase,
    };
    (name, shape)
}
