//! PE resource directories are three levels deep. A leaf remains an
//! ordinary export even when no presentation for its type is available.
mod export;
use super::super::{ArchiveError, EntryId, FormatDetail};
use super::image::Sections;
use super::index::{Index, Ranges, Span, bad, component, le16, le32};
use std::collections::{BTreeMap, BTreeSet};

fn type_label(kind: u64) -> Option<&'static str> {
    Some(match kind {
        1 => "CURSOR",
        2 => "BITMAP",
        3 => "ICON",
        4 => "MENU",
        5 => "DIALOG",
        6 => "STRING",
        7 => "FONTDIR",
        8 => "FONT",
        9 => "ACCELERATOR",
        10 => "RCDATA",
        11 => "MESSAGETABLE",
        12 => "GROUP_CURSOR",
        14 => "GROUP_ICON",
        16 => "VERSION",
        17 => "DLGINCLUDE",
        19 => "PLUGPLAY",
        20 => "VXD",
        21 => "ANICURSOR",
        22 => "ANIICON",
        23 => "HTML",
        24 => "MANIFEST",
        _ => return None,
    })
}
struct Key {
    id: Option<u64>,
    text: String,
    raw: Vec<u8>,
}
impl Key {
    fn number(id: u64, depth: usize) -> Self {
        let text = if depth == 0 { type_label(id) } else { None }
            .map(str::to_owned)
            .unwrap_or_else(|| id.to_string());
        Key {
            id: Some(id),
            text,
            raw: (id as u32).to_le_bytes().to_vec(),
        }
    }
    fn detail(&self) -> String {
        match self.id {
            Some(n) if self.text != n.to_string() => format!("{} ({n})", self.text),
            Some(n) => format!("ID {n}"),
            None => format!("Name {}", self.text),
        }
    }
}
struct Resource {
    kind: u64,
    name: Option<u64>,
    language: u64,
    data: Span,
    record: u64,
    path: String,
    entry: EntryId,
}
struct Tree<'a> {
    root: Span,
    sections: &'a Sections,
    occupied: Ranges,
    // Multiple leaves may use the very same string or data region.
    names: BTreeSet<u64>,
    data: BTreeMap<u64, u64>,
    leaves: Vec<Resource>,
}

impl Tree<'_> {
    fn key(
        &mut self,
        index: &mut Index<'_>,
        value: u64,
        depth: usize,
    ) -> Result<Key, ArchiveError> {
        if value < 0x8000_0000 {
            return Ok(Key::number(value, depth));
        }
        let offset = value & 0x7fff_ffff;
        let size = le16(&index.read(self.root.part(offset, 2)?)?, 0);
        if self.names.insert(offset) {
            self.occupied.add(self.root.part(offset, 2 + 2 * size)?)?;
        }
        let raw = index.read(self.root.table(offset + 2, size, 2)?)?;
        let decoded = String::from_utf16(
            &raw.as_chunks::<2>()
                .0
                .iter()
                .map(|b| u16::from_le_bytes(*b))
                .collect::<Vec<_>>(),
        )
        .map_err(|_| bad("resource name is not UTF-16"))?;
        let mut text = component(decoded.as_bytes());
        if depth == 0 || text.bytes().all(|b| b.is_ascii_digit()) {
            text.insert_str(0, "name-");
        }
        Ok(Key {
            id: None,
            text,
            raw,
        })
    }

    fn directory(
        &mut self,
        index: &mut Index<'_>,
        offset: u64,
        keys: &mut Vec<Key>,
    ) -> Result<(), ArchiveError> {
        let header = self.root.part(offset, 16)?;
        self.occupied.add(header)?;
        let b = index.read(header)?;
        let named = le16(&b, 12);
        let count = named + le16(&b, 14);
        let rows = self.root.table(offset + 16, count, 8)?;
        self.occupied.add(rows)?;
        index.retain(128)?;
        for i in 0..count {
            let item = index.read(rows.part(i * 8, 8)?)?;
            let value = le32(&item, 0);
            let pointer = le32(&item, 4);
            let subdirectory = pointer >= 0x8000_0000;
            if (i < named) != (value >= 0x8000_0000) || subdirectory != (keys.len() < 2) {
                return Err(bad("resource directory depth or key type"));
            }
            keys.push(self.key(index, value, keys.len())?);
            if subdirectory {
                self.directory(index, pointer & 0x7fff_ffff, keys)?;
            } else {
                self.leaf(index, pointer, keys)?;
            }
            keys.pop();
        }
        Ok(())
    }

    fn leaf(&mut self, index: &mut Index<'_>, at: u64, keys: &[Key]) -> Result<(), ArchiveError> {
        let header = self.root.part(at, 16)?;
        self.occupied.add(header)?;
        let b = index.read(header)?;
        let (rva, len) = (le32(&b, 0), le32(&b, 4));
        let span = self.sections.map(rva, len)?;
        if len > 0 && self.data.get(&span.at) != Some(&len) {
            self.occupied.add(span)?;
            self.data.insert(span.at, len);
        }
        let (kind, name, lang) = (&keys[0], &keys[1], &keys[2]);
        let path = format!("{}/{}/{}", kind.text, name.text, lang.text);
        let details = vec![
            FormatDetail::new("Resource type", kind.detail()),
            FormatDetail::new("Resource name", name.detail()),
            FormatDetail::new("Language", lang.detail()),
            FormatDetail::new("Code page", le32(&b, 8).to_string()),
            FormatDetail::new(
                "Resource entry",
                format!("Byte {}. Original data at byte {}.", header.at, span.at),
            ),
        ];
        let entry = index.raw(format!("Resources/{path}.bin"), &name.raw, span, details)?;
        if let (Some(kind @ (1 | 2 | 3 | 6 | 12 | 14 | 16)), Some(language)) = (kind.id, lang.id) {
            index.retain(256 + path.len() as u64)?;
            self.leaves.push(Resource {
                kind,
                name: name.id,
                language,
                data: span,
                record: header.at,
                path,
                entry,
            })
        }
        Ok(())
    }
}

pub(super) fn read(
    index: &mut Index<'_>,
    sections: &Sections,
    root: Span,
) -> Result<(), ArchiveError> {
    let mut tree = Tree {
        root,
        sections,
        occupied: Ranges::default(),
        names: BTreeSet::new(),
        data: BTreeMap::new(),
        leaves: Vec::new(),
    };
    tree.directory(index, 0, &mut Vec::with_capacity(3))?;
    export::convert(index, &tree.leaves)
}
