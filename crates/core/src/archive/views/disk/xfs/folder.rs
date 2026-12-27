//! The names in a folder: in its inode when they fit there, or in blocks. A
//! folder with many names also has an index, which a reader of all of them does
//! not need.
use super::super::tree::{Name, Part};
use super::extents::{self, Extent};
use super::inode::{Form, Inode};
use super::{ArchiveError, Index, Volume, bad, be16, be32, be64};

/// The index of a folder starts there, in bytes.
const INDEX: u64 = 32 << 30;

pub(super) struct Folder {
    inode: u64,
    /// The names in the inode.
    own: Option<Part<u64>>,
    extents: Vec<Extent>,
    /// The next block of names, and the first one of the index.
    next: u64,
    end: u64,
}

/// The type of an item as the bits of a mode.
fn kind(byte: u8) -> Option<u32> {
    Some(match byte {
        1 => 0x8000,
        2 => 0x4000,
        3 => 0x2000,
        4 => 0x6000,
        5 => 0x1000,
        6 => 0xc000,
        7 => 0xa000,
        _ => return None,
    })
}

impl Folder {
    pub fn open(ix: &mut Index<'_>, v: &mut Volume, inode: &Inode) -> Result<Self, ArchiveError> {
        let mut folder = Self {
            inode: inode.number,
            own: None,
            extents: Vec::new(),
            next: 0,
            end: 0,
        };
        let fork = inode.data()?;
        if fork.form == Form::Local {
            let bytes = usize::try_from(inode.size)
                .ok()
                .and_then(|size| fork.bytes.get(..size))
                .ok_or_else(|| bad("its inode has no room for its names"))?;
            folder.own = Some(short(bytes, v.has_types));
            return Ok(folder);
        }
        folder.extents = extents::read(ix, v, inode, fork, true)?;
        folder
            .extents
            .retain(|extent| extent.first < INDEX / v.block);
        for extent in &folder.extents {
            v.claims
                .take(ix, extent.block, extent.count, inode.number)?;
        }
        let end = folder
            .extents
            .last()
            .map_or(0, |last| last.first + last.count);
        folder.end = (end * v.block).div_ceil(v.folder_block);
        if end == 0 {
            return Err(bad("it has no blocks"));
        }
        Ok(folder)
    }

    /// The names in the next block.
    pub fn next(
        &mut self,
        ix: &mut Index<'_>,
        v: &mut Volume,
    ) -> Result<Option<Part<u64>>, ArchiveError> {
        if let Some(own) = self.own.take() {
            return Ok(Some(own));
        }
        let per = v.folder_block / v.block;
        loop {
            // An extent can be a long way behind the one before.
            let at = self.next * per;
            let Some(extent) = self.extents.iter().find(|e| e.first + e.count > at) else {
                return Ok(None);
            };
            if extent.first >= at + per {
                self.next = extent.first / per;
                continue;
            }
            self.next += 1;
            let number = self.next - 1;
            let part = match self.block(ix, v, at, per) {
                Ok(bytes) => blocks(&bytes, v, self.inode),
                Err(error) => match super::apart(Err::<(), _>(error))? {
                    Err(problem) => Part {
                        names: Vec::new(),
                        problem: Some(problem.reason),
                    },
                    Ok(()) => continue,
                },
            };
            let problem = part.problem.map(|problem| {
                let problem = problem
                    .trim_start_matches("Damaged: ")
                    .trim_end_matches('.');
                format!("block {number}: {problem}")
            });
            return Ok(Some(Part { problem, ..part }));
        }
    }

    /// The bytes of the block of names that starts at the block `at` of the
    /// folder. It can be in several extents.
    fn block(
        &self,
        ix: &mut Index<'_>,
        v: &Volume,
        at: u64,
        per: u64,
    ) -> Result<Vec<u8>, ArchiveError> {
        let mut bytes = Vec::new();
        let mut at = at;
        let end = at + per;
        while at < end {
            let extent = self
                .extents
                .iter()
                .find(|e| (e.first..e.first + e.count).contains(&at))
                .filter(|extent| !extent.unwritten)
                .ok_or_else(|| bad("a part of it is missing"))?;
            let within = at - extent.first;
            let count = (extent.count - within).min(end - at);
            let area = v.region(extent.block, extent.count)?;
            bytes.extend(ix.read(area.part(within * v.block, count * v.block)?)?);
            at += count;
        }
        Ok(bytes)
    }
}

/// Names in an inode, without the ones of the folder itself and of the one
/// above.
fn short(bytes: &[u8], has_types: bool) -> Part<u64> {
    let mut part = Part {
        names: Vec::new(),
        problem: None,
    };
    let wrong = "its names in the inode are wrong";
    let [count, wide, rest @ ..] = bytes else {
        part.problem = Some(wrong.into());
        return part;
    };
    let number = if *wide == 0 { 4 } else { 8 };
    let mut rest = rest.get(number..).unwrap_or_default();
    for _ in 0..*count {
        let Some(len) = rest.first().map(|len| usize::from(*len)) else {
            part.problem = Some(wrong.into());
            break;
        };
        let types = usize::from(has_types);
        let Some((record, more)) = rest.split_at_checked(3 + len + types + number) else {
            part.problem = Some(wrong.into());
            break;
        };
        rest = more;
        let id = record[3 + len + types..].iter();
        part.names.push(Name {
            id: id.fold(0, |id, byte| id << 8 | u64::from(*byte)),
            kind: has_types.then(|| kind(record[3 + len])).flatten(),
            raw: record[3..3 + len].to_vec(),
        });
    }
    part
}

/// The names in a block. One block alone has its index at the end.
fn blocks(bytes: &[u8], v: &Volume, inode: u64) -> Part<u64> {
    let mut part = Part {
        names: Vec::new(),
        problem: None,
    };
    let (one, many, header) = if v.is_v5 {
        (b"XDB3", b"XDD3", 64)
    } else {
        (b"XD2B", b"XD2D", 16)
    };
    let end = if bytes[..4] == *one {
        let len = bytes.len();
        let index = be32(bytes, len - 8).saturating_mul(8).saturating_add(8);
        (len as u64).checked_sub(index)
    } else if bytes[..4] == *many {
        Some(bytes.len() as u64)
    } else {
        None
    };
    let Some(end) = end.map(|end| end as usize).filter(|end| *end >= header) else {
        part.problem = Some("it has a wrong header".into());
        return part;
    };
    // The names can still be read.
    if let Err(problem) = v.check(bytes, (4, 24, 40), inode) {
        part.problem = Some(problem.into());
    }
    let types = usize::from(v.has_types);
    let mut at = header;
    while at < end {
        let rest = &bytes[at..end];
        let is_free = rest.starts_with(&[0xff, 0xff]);
        let len = match rest {
            [_, _, high, low, ..] if is_free => usize::from(*high) << 8 | usize::from(*low),
            [_, _, _, _, _, _, _, _, len, ..] => {
                (11 + usize::from(*len) + types).next_multiple_of(8)
            }
            _ => 0,
        };
        // Each record repeats its place in its last two bytes.
        if len < 8 || !len.is_multiple_of(8) || len > rest.len() || be16(rest, len - 2) != at as u64
        {
            part.problem.get_or_insert("it has a wrong record".into());
            break;
        }
        at += len;
        if is_free {
            continue;
        }
        let name = &rest[9..9 + usize::from(rest[8])];
        let id = be64(rest, 0);
        match name {
            b"." if id == inode => {}
            b"." => {
                part.problem
                    .get_or_insert("it belongs to another folder".into());
            }
            b".." => {}
            _ => part.names.push(Name {
                id,
                kind: v.has_types.then(|| kind(rest[9 + name.len()])).flatten(),
                raw: name.to_vec(),
            }),
        }
    }
    part
}
