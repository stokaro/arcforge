//! AA01 and YAA1 use the same self-sized fields. The blob descriptors in
//! each header name consecutive ranges immediately after the header.
use std::collections::BTreeSet;

use super::super::digest::{Algorithm, Check, Recorded};
use super::super::model::{Body, Item, Kind, Owner};
use super::{ArchiveError, bad};

struct Field<'a> {
    tag: u8,
    value: &'a [u8],
}

impl<'a> Field<'a> {
    fn read(data: &mut &'a [u8]) -> Result<Self, ArchiveError> {
        let tag = take(data, 1)?[0];
        let width = match tag {
            b'*' => 0,
            b'1' => 1,
            b'2' | b'A' => 2,
            b'4' | b'B' | b'F' => 4,
            b'8' | b'C' | b'S' => 8,
            b'T' => 12,
            b'G' => 20,
            b'H' => 32,
            b'I' => 48,
            b'J' => 64,
            b'P' => u16::from_le_bytes(take(data, 2)?.try_into().unwrap()) as usize,
            _ => return Err(bad("unknown field encoding")),
        };
        Ok(Self {
            tag,
            value: take(data, width)?,
        })
    }

    fn number(&self) -> Result<u64, ArchiveError> {
        if !matches!(self.tag, b'1' | b'2' | b'4' | b'8') {
            return Err(bad("expected an integer"));
        }
        Ok(little(self.value))
    }

    fn path(&self) -> Result<Vec<u8>, ArchiveError> {
        if self.tag != b'P' || self.value.contains(&0) || std::str::from_utf8(self.value).is_err() {
            return Err(bad("invalid path or link"));
        }
        Ok(self.value.to_vec())
    }

    fn check(&self, algorithm: Algorithm) -> Result<Recorded, ArchiveError> {
        if !(b'F'..=b'J').contains(&self.tag) {
            return Err(bad("expected a digest"));
        }
        Recorded::from_bytes(algorithm, self.value).ok_or_else(|| bad("wrong digest size"))
    }
}

fn take<'a>(input: &mut &'a [u8], n: usize) -> Result<&'a [u8], ArchiveError> {
    let (a, b) = input
        .split_at_checked(n)
        .ok_or_else(|| bad("field extends past its header"))?;
    *input = b;
    Ok(a)
}

fn little(bytes: &[u8]) -> u64 {
    let mut number = [0; 8];
    number[..bytes.len()].copy_from_slice(bytes);
    u64::from_le_bytes(number)
}

fn kind(n: u64) -> Result<Kind, ArchiveError> {
    Ok(match u8::try_from(n).map_err(|_| bad("invalid type"))? {
        b'F' => Kind::File,
        b'D' => Kind::Directory,
        b'L' => Kind::Symlink,
        b'B' => Kind::BlockDevice,
        b'C' => Kind::CharDevice,
        b'P' => Kind::Fifo,
        b'S' => Kind::Socket,
        b'H' => Kind::Other("Hard link".into()),
        _ => {
            return Err(ArchiveError::Unsupported(format!(
                "Apple Archive entry type {n} is not supported"
            )));
        }
    })
}

/// Parse a whole header before using any offset or trusting a file size.
pub(super) fn read(
    mut fields: &[u8],
    header: u64,
    start: u64,
    part: usize,
) -> Result<(Option<Item>, u64), ArchiveError> {
    let mut names = BTreeSet::new();
    let mut item = Item::new(Vec::new(), Kind::File);
    item.offset = header;
    item.utf8 = true;
    let mut size = None;
    let mut checks = Vec::new();
    let mut end = start;
    let mut metadata = false;
    while !fields.is_empty() {
        let key = take(&mut fields, 3)?;
        if !names.insert(key) {
            return Err(bad("duplicate field"));
        }
        let field = Field::read(&mut fields)?;
        let blob = (b'A'..=b'C').contains(&field.tag);
        match key {
            b"TYP" => {
                let ty = field.number()?;
                metadata = ty == u64::from(b'M');
                if !metadata {
                    item.kind = kind(ty)?;
                }
            }
            b"PAT" => item.name = field.path()?,
            b"LNK" => item.target = field.path()?,
            b"MOD" => item.mode = Some((field.number()? & 0o7777) as u32),
            b"UID" => item.owner = Owner::id(field.number()?),
            b"GID" => item.group = Owner::id(field.number()?),
            b"MTM" => {
                if !matches!(field.tag, b'S' | b'T') {
                    return Err(bad("invalid modification time"));
                }
                let (seconds, nanos) = field.value.split_at(8);
                if little(nanos) >= 1_000_000_000 {
                    return Err(bad("invalid fractional seconds"));
                }
                item.modified = Some(i64::from_le_bytes(seconds.try_into().unwrap()));
            }
            b"SIZ" => size = Some(field.number()?),
            b"DAT" => {
                if !blob {
                    return Err(bad("invalid data descriptor"));
                }
                item.size = little(field.value);
                item.body = Body::Range { part, offset: end };
            }
            b"CKS" => checks.push(field.check(Algorithm::Cksum)?),
            b"SH1" => checks.push(field.check(Algorithm::Sha1)?),
            b"SH2" => checks.push(field.check(Algorithm::Sha256)?),
            b"SH3" => checks.push(field.check(Algorithm::Sha384)?),
            b"SH5" => checks.push(field.check(Algorithm::Sha512)?),
            _ => {}
        }
        if blob {
            end = end
                .checked_add(little(field.value))
                .ok_or_else(|| bad("blob length overflow"))?;
        }
    }
    let has = |key: &[u8]| names.contains(key);
    if !has(b"TYP") {
        return Err(bad("missing entry type"));
    }
    if metadata {
        if has(b"DAT") || !checks.is_empty() {
            return Err(bad("file fields on a metadata entry"));
        }
        return Ok((None, end));
    }
    if !has(b"PAT") {
        return Err(bad("missing path"));
    }
    if item.kind == Kind::File {
        if !has(b"DAT") {
            return Err(ArchiveError::Unsupported(
                "Apple Archive has a manifest or reference without file data".into(),
            ));
        }
        if size.is_some_and(|n| n != item.size) {
            return Err(bad("file size differs from its data length"));
        }
        item.check = match checks.len() {
            0 => None,
            1 => checks.pop().map(Check::Digest),
            _ => Some(Check::Together(checks)),
        };
    } else if has(b"DAT") || !checks.is_empty() {
        return Err(bad("file data or digest on a non-file"));
    }
    if item.kind == Kind::Symlink {
        if item.target.is_empty() {
            return Err(bad("empty link target"));
        }
        item.facts.push((
            "Link target",
            String::from_utf8_lossy(&item.target).into_owned(),
        ));
    }
    if item.name.is_empty() || item.name == b"." {
        if item.kind != Kind::Directory {
            return Err(bad("empty file name"));
        }
        return Ok((None, end));
    }
    Ok((Some(item), end))
}
