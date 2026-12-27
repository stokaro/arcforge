//! Extended attributes: at the end of an inode, and in one block that any
//! number of inodes with the same attributes point to. A small file or
//! folder can have its data in one of them (`inline_data`).
use super::super::claims::SYSTEM;
use super::{Index, Inode, Volume, bad, check, le16, le32};
use crate::archive::ArchiveError;
use std::collections::HashMap;

const MAGIC: u64 = 0xea02_0000;
/// How many inodes may share an attribute block is not limited, so the ones
/// that were read are kept.
const KEPT: usize = 1024;

/// Names with the size of each value.
pub(super) type Names = Vec<(String, u64)>;

#[derive(Default)]
pub(super) struct Blocks(HashMap<u64, Result<Names, &'static str>>);

#[derive(Default)]
pub(super) struct Attributes {
    pub names: Names,
    /// The value of `system.data`, the rest of inline data.
    pub inline: Option<Vec<u8>>,
    /// Why some of them are missing.
    pub problem: Option<&'static str>,
}

fn prefix(index: u8) -> &'static str {
    match index {
        1 => "user.",
        2 => "system.posix_acl_access",
        3 => "system.posix_acl_default",
        4 => "trusted.",
        6 => "security.",
        7 => "system.",
        8 => "system.richacl",
        9 => "encryption.",
        10 => "gnu.",
        _ => "",
    }
}

struct Entry<'a> {
    name: String,
    size: u64,
    value: Option<&'a [u8]>,
}

/// The entries from `at` in `area`. Values count from `base`.
fn entries(area: &[u8], mut at: usize, base: usize) -> Result<Vec<Entry<'_>>, &'static str> {
    const WRONG: &str = "its extended attributes are damaged";
    let mut found = Vec::new();
    // Four zero bytes end the list, unless it fills the space.
    while area.len().saturating_sub(at) >= 4 && le32(area, at) != 0 {
        let head = area.get(at..at + 16).ok_or(WRONG)?;
        let end = at + 16 + usize::from(head[0]);
        let raw = area.get(at + 16..end).ok_or(WRONG)?;
        let (inode, size) = (le32(head, 4), le32(head, 8));
        let value = if inode != 0 {
            None // The value has an inode of its own (`ea_inode`).
        } else {
            let start = base + le16(head, 2) as usize;
            let end = start.checked_add(size as usize).ok_or(WRONG)?;
            Some(area.get(start..end).ok_or(WRONG)?)
        };
        let name = match prefix(head[1]) {
            "" => format!("({}).{}", head[1], String::from_utf8_lossy(raw)),
            known => format!("{known}{}", String::from_utf8_lossy(raw)),
        };
        found.push(Entry { name, size, value });
        at = end.next_multiple_of(4);
    }
    Ok(found)
}

pub(super) fn read(
    ix: &mut Index<'_>,
    v: &mut Volume,
    blocks: &mut Blocks,
    inode: &Inode,
) -> Result<Attributes, ArchiveError> {
    let mut all = Attributes::default();
    if inode.data.len() >= 132 {
        let start = 128 + le16(&inode.data, 128) as usize;
        if start + 4 <= inode.data.len() && le32(&inode.data, start) == MAGIC {
            match entries(&inode.data, start + 4, start + 4) {
                Ok(found) => {
                    for entry in found {
                        if entry.name == "system.data" {
                            all.inline = Some(entry.value.unwrap_or_default().to_vec());
                        } else {
                            all.names.push((entry.name, entry.size));
                        }
                    }
                }
                Err(problem) => all.problem = Some(problem),
            }
        }
    }
    let number = inode.attributes;
    if number == 0 {
        return Ok(all);
    }
    if !blocks.0.contains_key(&number) {
        let found = block(ix, v, number)?;
        for (name, _) in found.iter().flatten() {
            ix.retain(name.len() as u64 + 32)?;
        }
        if blocks.0.len() >= KEPT {
            blocks.0.clear();
        }
        blocks.0.insert(number, found);
    }
    match &blocks.0[&number] {
        Ok(names) => all.names.extend(names.iter().cloned()),
        Err(problem) => all.problem = Some(problem),
    }
    Ok(all)
}

fn block(
    ix: &mut Index<'_>,
    v: &mut Volume,
    number: u64,
) -> Result<Result<Names, &'static str>, ArchiveError> {
    let place = match v.blocks(ix, number, 1, None) {
        Ok(place) => place,
        Err(ArchiveError::InvalidArchive(_)) => {
            return Ok(Err("its extended attributes are not in the image"));
        }
        Err(error) => return Err(error),
    };
    let data = ix.read(place)?;
    if le32(&data, 0) != MAGIC {
        return Ok(Err("its block of extended attributes has other data"));
    }
    v.claims.take(ix, number, 1, SYSTEM)?;
    if let Some(seed) = v.seed
        && !check::attributes(seed, number, &data)
    {
        return Ok(Err(
            "the checksum of its block of extended attributes is wrong",
        ));
    }
    Ok(entries(&data, 32, 0).map(|found| {
        found
            .into_iter()
            .map(|entry| (entry.name, entry.size))
            .collect()
    }))
}

/// Data that is stored in the inode: its map, then the attribute.
pub(super) fn inline(inode: &Inode, attributes: &Attributes) -> Result<Vec<u8>, ArchiveError> {
    let mut data = inode.map().to_vec();
    if let Some(rest) = &attributes.inline {
        data.extend_from_slice(rest);
    }
    let size = usize::try_from(inode.size).unwrap_or(usize::MAX);
    if size > data.len() {
        return Err(bad("its inline data is shorter than its size"));
    }
    data.truncate(size);
    Ok(data)
}
