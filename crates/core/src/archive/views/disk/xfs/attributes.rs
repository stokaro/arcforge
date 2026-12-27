//! The names of the extended attributes of a file. They are only shown.
use super::extents;
use super::inode::{Form, Inode};
use super::{ArchiveError, Index, Volume, apart, bad, be16, be32};

/// What is shown at most.
const MOST: usize = 256;

/// The names with the sizes of their values, and why some are missing.
pub(super) fn list(
    ix: &mut Index<'_>,
    v: &mut Volume,
    inode: &Inode,
) -> Result<(Vec<String>, Option<String>), ArchiveError> {
    let mut names = Vec::new();
    let result = read(ix, v, inode, &mut names);
    let problem = apart(result)?.err().map(|problem| {
        let reason = problem.reason.trim_start_matches("Damaged: ");
        reason.trim_end_matches('.').to_owned()
    });
    ix.retain(names.iter().map(|name| name.len() as u64 + 24).sum())?;
    Ok((names, problem))
}

fn read(
    ix: &mut Index<'_>,
    v: &mut Volume,
    inode: &Inode,
    names: &mut Vec<String>,
) -> Result<(), ArchiveError> {
    let Some(fork) = inode.more()? else {
        return Ok(());
    };
    match fork.form {
        Form::Local => return short(fork.bytes, names),
        Form::Extents if fork.extents == 0 => return Ok(()),
        _ => {}
    }
    // The map is read once for each name of the file.
    for extent in extents::read(ix, v, inode, fork, false)? {
        for number in 0..extent.count {
            if names.len() >= MOST {
                return Ok(());
            }
            let block = ix.read(v.region(extent.block + number, 1)?)?;
            // Other blocks are of the index, or have long values.
            let magic = if v.is_v5 { 0x3bee } else { 0xfbee };
            if be16(&block, 8) == magic {
                v.check(&block, (12, 32, 48), inode.number).map_err(bad)?;
                leaf(&block, v.is_v5, names)?;
            }
        }
    }
    Ok(())
}

fn show(names: &mut Vec<String>, flags: u8, name: &[u8], size: u64) {
    /// It is being written, and it names the folder of the file.
    const HIDDEN: u8 = 0x80 | 0x08;
    if flags & HIDDEN == 0 && names.len() < MOST {
        let space = match flags & 6 {
            2 => "trusted",
            4 => "security",
            _ => "user",
        };
        // Access lists are kept under names of their own.
        let name = String::from_utf8_lossy(name);
        let name = match (space, &*name) {
            ("trusted", "SGI_ACL_FILE") => "system.posix_acl_access".into(),
            ("trusted", "SGI_ACL_DEFAULT") => "system.posix_acl_default".into(),
            _ => format!("{space}.{name}"),
        };
        names.push(format!("{name} ({size} bytes)"));
    }
}

fn wrong() -> ArchiveError {
    bad("its attributes have a wrong record")
}

fn short(bytes: &[u8], names: &mut Vec<String>) -> Result<(), ArchiveError> {
    let [_, _, count, _, rest @ ..] = bytes else {
        return Err(wrong());
    };
    let mut rest = rest;
    for _ in 0..*count {
        let [len, value, flags, ..] = *rest else {
            return Err(wrong());
        };
        let (len, value) = (usize::from(len), usize::from(value));
        let (record, more) = rest.split_at_checked(3 + len + value).ok_or_else(wrong)?;
        show(names, flags, &record[3..3 + len], value as u64);
        rest = more;
    }
    Ok(())
}

fn leaf(block: &[u8], is_v5: bool, names: &mut Vec<String>) -> Result<(), ArchiveError> {
    const LOCAL: u8 = 1;
    let (count, first) = if is_v5 { (56, 80) } else { (12, 32) };
    let entries = block[first..].as_chunks::<8>().0;
    let entries = entries
        .get(..be16(block, count) as usize)
        .ok_or_else(wrong)?;
    for entry in entries {
        let record = block.get(be16(entry, 4) as usize..).unwrap_or_default();
        let flags = entry[6];
        let (at, size) = match record.len() {
            0..9 => return Err(wrong()),
            _ if flags & LOCAL != 0 => (2, be16(record, 0)),
            _ => (8, be32(record, 4)),
        };
        let end = at + 1 + usize::from(record[at]);
        show(
            names,
            flags,
            record.get(at + 1..end).ok_or_else(wrong)?,
            size,
        );
    }
    Ok(())
}
