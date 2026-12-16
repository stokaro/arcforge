//! CFB sibling links form a binary tree for each storage. Directory IDs are
//! positions, not names. Even repeated names must keep independent streams.
use std::collections::BTreeMap;
use std::sync::Arc;

use super::super::{ArchiveError, ArchiveLimits, FormatDetail};
use super::layout::{FREE, Opening, Stream, bad, short, word};

#[derive(Debug)]
pub(super) struct Slot {
    pub id: u32,
    pub at: u64,
    pub raw: Vec<u8>,
    pub storage: bool,
    left: u32,
    right: u32,
    child: u32,
    pub class: [u8; 16],
    state: u32,
    created: u64,
    modified: u64,
    pub start: u32,
    pub size: u64,
}

fn long(b: &[u8], at: usize) -> u64 {
    u64::from(word(b, at)) | u64::from(word(b, at + 4)) << 32
}

pub(super) fn hex(b: &[u8]) -> String {
    b.iter().map(|byte| format!("{byte:02x}")).collect()
}

impl Slot {
    fn parse(id: u32, at: u64, b: &[u8], version: u16) -> Result<Self, ArchiveError> {
        let kind = b[66];
        if !matches!((id, kind), (0, 5) | (1.., 1 | 2)) {
            return Err(bad("invalid directory object type"));
        }
        let length = usize::from(short(b, 64));
        if !(4..=64).contains(&length) || !length.is_multiple_of(2) || short(b, length - 2) != 0 {
            return Err(bad("invalid UTF-16 directory name length"));
        }
        let child = word(b, 76);
        if kind == 2 && child != FREE {
            return Err(bad("a stream has children"));
        }
        // Version 3 readers ignore the high word of the stream size.
        let size = if version == 3 {
            u64::from(word(b, 120))
        } else {
            long(b, 120)
        };
        if kind == 1 && size != 0 {
            return Err(bad("storage with a nonzero stream length"));
        }
        Ok(Self {
            id,
            at,
            raw: b[..length - 2].to_vec(),
            storage: kind != 2,
            left: word(b, 68),
            right: word(b, 72),
            child,
            class: b[80..96].try_into().expect("16-byte class ID"),
            state: word(b, 96),
            created: long(b, 100),
            modified: long(b, 108),
            start: word(b, 116),
            size,
        })
    }

    /// The common [5] prefix makes property streams usable as files.
    /// Use a visible escape for malformed pairs. Preserve the original
    /// code units separately and never turn one component into a path.
    pub fn component(&self) -> Result<String, ArchiveError> {
        let mut name = String::new();
        for ch in char::decode_utf16(self.raw.as_chunks::<2>().0.iter().map(|p| short(p, 0))) {
            match ch {
                Ok('/' | '\\' | '\0') => return Err(bad("separator or null in a storage name")),
                Ok(c) if c.is_control() => name.push_str(&format!("[{}]", c as u32)),
                Ok(c) => name.push(c),
                Err(e) => name.push_str(&format!("[U+{:04X}]", e.unpaired_surrogate())),
            }
        }
        if name == "." || name == ".." {
            return Err(bad("relative storage name"));
        }
        Ok(name)
    }

    pub fn details(&self) -> Vec<FormatDetail> {
        let mut info = vec![
            FormatDetail::new("CFB directory ID", self.id.to_string()),
            FormatDetail::new("Name (UTF-16LE)", hex(&self.raw)),
        ];
        if self.class != [0; 16] {
            info.push(FormatDetail::new(
                "Class ID (stored bytes)",
                hex(&self.class),
            ));
        }
        if self.state != 0 {
            info.push(FormatDetail::new(
                "State bits",
                format!("0x{:08x}", self.state),
            ));
        }
        for (label, t) in [
            ("Created (FILETIME)", self.created),
            ("Modified (FILETIME)", self.modified),
        ] {
            if t != 0 {
                info.push(FormatDetail::new(label, t.to_string()));
            }
        }
        info
    }
}

#[derive(Debug)]
pub(super) struct Member {
    pub slot: Slot,
    pub path: String,
    pub stream: Stream,
}

#[derive(Default)]
pub(super) struct Directory {
    next: u32,
    slots: BTreeMap<u32, Slot>,
}

impl Directory {
    pub fn read(
        &mut self,
        sector: &[u8],
        at: u64,
        version: u16,
        limits: &ArchiveLimits,
    ) -> Result<(), ArchiveError> {
        for (i, b) in sector.as_chunks::<128>().0.iter().enumerate() {
            let id = self.next;
            self.next = self
                .next
                .checked_add(1)
                .ok_or_else(|| bad("too many directory slots"))?;
            if b[66] == 0 {
                continue;
            }
            if self.slots.len() as u64 > limits.max_entries {
                return Err(ArchiveError::LimitExceeded("compound file entries".into()));
            }
            let slot = Slot::parse(id, at + (i * 128) as u64, b, version)?;
            self.slots.insert(id, slot);
        }
        Ok(())
    }

    pub fn root(&self) -> Result<&Slot, ArchiveError> {
        let root = self
            .slots
            .get(&0)
            .ok_or_else(|| bad("missing root storage"))?;
        if root.left != FREE || root.right != FREE || root.component()? != "Root Entry" {
            return Err(bad("invalid root storage"));
        }
        Ok(root)
    }

    pub fn members(
        mut self,
        opening: &Opening<'_>,
        mut take: impl FnMut(&Slot) -> Result<Stream, ArchiveError>,
    ) -> Result<Vec<Member>, ArchiveError> {
        let root = self
            .slots
            .remove(&0)
            .ok_or_else(|| bad("missing root storage"))?;
        let mut pending = vec![(root.child, Arc::<str>::from(""), 0usize)];
        let mut members = Vec::new();
        let mut names = 0u64;
        while let Some((id, parent, depth)) = pending.pop() {
            if id == FREE {
                continue;
            }
            opening.check()?;
            let slot = self
                .slots
                .remove(&id)
                .ok_or_else(|| bad("cyclic, shared or missing directory object"))?;
            let mut path = format!("{parent}{}", slot.component()?);
            if slot.storage {
                path.push('/');
            }
            if depth >= 256 || path.len() > 16 * 1024 {
                return Err(ArchiveError::LimitExceeded("compound storage path".into()));
            }
            names = names.saturating_add(path.len() as u64);
            if opening.read.saturating_add(names) > opening.limits.max_metadata_bytes {
                return Err(ArchiveError::LimitExceeded("compound storage paths".into()));
            }
            pending.push((slot.right, parent.clone(), depth));
            pending.push((slot.left, parent, depth));
            let stream = if slot.storage {
                pending.push((slot.child, Arc::from(path.as_str()), depth + 1));
                Stream::default()
            } else {
                take(&slot)?
            };
            members.push(Member { slot, path, stream });
        }
        if !self.slots.is_empty() {
            return Err(bad("unreachable directory object"));
        }
        Ok(members)
    }
}
