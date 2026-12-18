//! InstallShield 3 `.Z` archives. Layout after agrif/unshield 0.2.0 (MIT),
//! checked against its samples and those of wfr/unshieldv3 (Apache-2.0).
//! The members are PKWARE DCL streams. The archive has no checksum.

use crate::bytes::{Cursor, at, latin1};
use crate::sink::Sink;
use crate::{Result, damaged};

pub const MAGIC: [u8; 8] = [0x13, 0x5d, 0x65, 0x8c, 0x3a, 0x01, 0x02, 0x00];
const HEADER: u64 = 255;
const STORED: u32 = 0x10;

pub fn unpack(data: &[u8], sink: &mut Sink) -> Result<()> {
    if !data.starts_with(&MAGIC) {
        return damaged("no InstallShield 3 signature");
    }
    let field = |at| Cursor::new(data, at);
    let files = field(12).u16()?;
    let size = u64::from(field(18).u32()?);
    let table = u64::from(field(41).u32()?);
    let directories = field(49).u16()?;
    if size > data.len() as u64 || table < HEADER || table > size {
        return damaged("archive size or table offset");
    }
    let data = at(data, 0, size)?;

    let mut pos = table;
    let mut names = Vec::new();
    for _ in 0..directories {
        let mut row = Cursor::new(data, pos);
        let (members, length, name) = (row.u16()?, row.u16()?, row.u16()?);
        let name = latin1(row.take(u64::from(name))?);
        names.push((members, name));
        if u64::from(length) < row.pos - pos {
            return damaged("directory record length");
        }
        pos += u64::from(length);
    }
    let listed: u64 = names.iter().map(|(n, _)| u64::from(*n)).sum();
    if listed != u64::from(files) {
        return damaged("the directories do not add up to the file count");
    }
    for (members, directory) in &names {
        for _ in 0..*members {
            let mut row = Cursor::new(data, pos + 3);
            let expanded = u64::from(row.u32()?);
            let packed = u64::from(row.u32()?);
            let offset = u64::from(row.u32()?);
            row.take(8)?;
            let length = u64::from(row.u16()?);
            let stored = row.u32()? & STORED != 0;
            let name = row.u8()?;
            let name = latin1(row.take(u64::from(name))?);
            if length < row.pos - pos {
                return damaged("file record length");
            }
            pos += length;
            if offset < HEADER || offset + packed > table {
                return damaged(format!("{name:?} lies outside the data"));
            }
            let packed = at(data, offset, packed)?;
            let body = if stored {
                sink.decode(packed, Some(expanded))?
            } else {
                sink.decode(explode::ExplodeReader::new(packed), Some(expanded))?
            };
            sink.put(&format!("{directory}/{name}"), &body, "size")?;
        }
    }
    Ok(())
}
