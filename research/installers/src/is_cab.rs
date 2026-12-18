//! InstallShield cabinets, `ISc(`: `data1.hdr` with `data1.cab`, `data2.cab`
//! and so on, or one `data1.cab` with its own table. Not a Microsoft cabinet.
//! Layout after twogood/unshield (MIT). The MD5 of each record is checked; the
//! oldest sets, whose version rule gives 0, have none.

use std::path::{Path, PathBuf};

use md5::{Digest, Md5};

use crate::bytes::{Cursor, at, latin1};
use crate::sink::Sink;
use crate::{Error, Result, damaged};

const MAGIC: &[u8] = b"ISc(";
const SPLIT: u16 = 1;
const OBFUSCATED: u16 = 2;
const COMPRESSED: u16 = 4;
const INVALID: u16 = 8;
const LINK_PREVIOUS: u8 = 1;

/// The major version in the version word. The rule is unshield's.
pub fn major(version: u32) -> u32 {
    match version >> 24 {
        1 => (version >> 12) & 0xf,
        2 | 4 => (version & 0xffff) / 100,
        _ => 0,
    }
}

struct Record {
    flags: u16,
    expanded: u64,
    packed: u64,
    offset: u64,
    md5: [u8; 16],
    name: u32,
    directory: u16,
    previous: u32,
    link: u8,
    volume: u16,
}

struct Header<'a> {
    data: &'a [u8],
    major: u32,
    table: u64,
    directories: u32,
    files: u32,
    records: u64,
}

impl Header<'_> {
    fn parse(data: &[u8]) -> Result<Header<'_>> {
        let mut row = Cursor::new(data, 0);
        if row.take(4)? != MAGIC {
            return damaged("no ISc( signature");
        }
        let major = major(row.u32()?);
        row.u32()?;
        let descriptor = u64::from(row.u32()?);
        if row.u32()? == 0 {
            return damaged("a data volume: its file table is in data1.hdr");
        }
        let field = |offset| Cursor::new(data, descriptor + offset).u32();
        let header = Header {
            data,
            major,
            table: descriptor + u64::from(field(0x0c)?),
            directories: field(0x1c)?,
            files: field(0x28)?,
            records: u64::from(field(0x2c)?),
        };
        Ok(header)
    }

    fn slot(&self, index: u64) -> Result<u32> {
        Cursor::new(self.data, self.table + index * 4).u32()
    }

    fn string(&self, offset: u32) -> Result<String> {
        let mut row = Cursor::new(self.data, self.table + u64::from(offset));
        if self.major < 17 {
            return Ok(latin1(row.cstr(1024)?));
        }
        let mut units = Vec::new();
        loop {
            match row.u16()? {
                0 => break,
                _ if units.len() == 1024 => return damaged("a name has no end"),
                unit => units.push(unit),
            }
        }
        String::from_utf16(&units).or_else(|_| damaged("a name is not UTF-16"))
    }

    fn record(&self, index: u32) -> Result<Record> {
        let index = u64::from(index);
        if self.major <= 5 {
            let slot = self.slot(u64::from(self.directories) + index)?;
            let mut row = Cursor::new(self.data, self.table + u64::from(slot));
            let name = row.u32()?;
            let directory = row.u32()? as u16;
            let flags = row.u16()?;
            let (expanded, packed) = (u64::from(row.u32()?), u64::from(row.u32()?));
            row.take(20)?;
            let offset = u64::from(row.u32()?);
            let md5 = row.take(16)?.try_into().unwrap_or_default();
            return Ok(Record {
                flags,
                expanded,
                packed,
                offset,
                md5,
                name,
                directory,
                previous: 0,
                link: 0,
                volume: 0,
            });
        }
        let mut row = Cursor::new(self.data, self.table + self.records + index * 0x57);
        let flags = row.u16()?;
        let (expanded, packed, offset) = (row.u64()?, row.u64()?, row.u64()?);
        let md5 = row.take(16)?.try_into().unwrap_or_default();
        row.take(16)?;
        let (name, directory) = (row.u32()?, row.u16()?);
        row.take(12)?;
        let previous = row.u32()?;
        row.take(4)?;
        Ok(Record {
            flags,
            expanded,
            packed,
            offset,
            md5,
            name,
            directory,
            previous,
            link: row.u8()?,
            volume: row.u16()?,
        })
    }
}

/// What a volume says about its first and last file, which may continue from
/// or into a neighbor.
struct Volume {
    data: Vec<u8>,
    first: u32,
    last: u32,
    first_part: (u64, u64),
    last_part: (u64, u64),
}

impl Volume {
    fn open(path: &Path, major: u32) -> Result<Volume> {
        let name = path.display();
        let Ok(data) = std::fs::read(path) else {
            return damaged(format!("volume {name} is missing"));
        };
        let mut row = Cursor::new(&data, 0);
        if row.take(4)? != MAGIC {
            return damaged(format!("{name} is not a volume"));
        }
        row.take(16)?;
        row.take(8)?;
        let (first, last) = (row.u32()?, row.u32()?);
        let mut word = || match major {
            0..=5 => row.u32().map(u64::from),
            _ => row.u64(),
        };
        let first_offset = word()?;
        word()?;
        let first_part = (first_offset, word()?);
        let last_offset = word()?;
        word()?;
        let last_part = (last_offset, word()?);
        Ok(Volume {
            data,
            first,
            last,
            first_part,
            last_part,
        })
    }
}

/// `header` is `data1.hdr`, or a `data1.cab` that holds its own table.
pub fn unpack(header: &Path, sink: &mut Sink) -> Result<()> {
    let bytes = std::fs::read(header).map_err(|e| Error::Damaged(e.to_string()))?;
    let table = Header::parse(&bytes)?;
    if u64::from(table.files) * 4 > bytes.len() as u64 {
        return damaged("more files than the table can hold");
    }
    let mut volumes: Vec<Volume> = Vec::new();
    for index in 0..table.files {
        let mut record = table.record(index)?;
        if record.flags & INVALID != 0 || record.name == 0 || record.offset == 0 {
            continue;
        }
        let name = table.string(record.name)?;
        let directory = match u32::from(record.directory) {
            n if n < table.directories => table.string(table.slot(u64::from(n))?)?,
            _ => return damaged(format!("{name:?} is in no directory")),
        };
        // A linked record names the data of an earlier one. Walking strictly
        // down also ends a loop of links.
        let mut at_record = index;
        while record.link & LINK_PREVIOUS != 0 {
            if record.previous >= at_record {
                return damaged(format!("{name:?} links forward"));
            }
            at_record = record.previous;
            record = table.record(at_record)?;
        }
        let path = format!("{directory}/{name}");
        let stored = stored(header, &table, &mut volumes, at_record, &record, &path)?;
        let body = match record.flags & COMPRESSED {
            0 => sink.decode(&stored[..], Some(record.expanded))?,
            _ => inflate_chunks(&stored, record.expanded, sink)?,
        };
        let check = match record.md5 {
            _ if table.major < 5 => "size",
            [0, ..] if record.md5.iter().all(|&b| b == 0) => "size",
            md5 if Md5::digest(&body)[..] == md5 => "md5",
            _ => return damaged(format!("MD5 of {name:?}")),
        };
        sink.put(&path, &body, check)?;
    }
    Ok(())
}

/// The stored bytes of a record, joined over volumes and with the
/// obfuscation undone.
fn stored(
    header: &Path,
    table: &Header<'_>,
    volumes: &mut Vec<Volume>,
    index: u32,
    record: &Record,
    name: &str,
) -> Result<Vec<u8>> {
    let size = match record.flags & COMPRESSED {
        0 => record.expanded,
        _ => record.packed,
    };
    let mut number = usize::from(record.volume);
    if table.major <= 5 {
        // Version 5 leaves the volume to the ranges in the volume headers.
        number = 1;
        loop {
            let volume = open(header, table, volumes, number)?;
            if (volume.first..=volume.last).contains(&index) {
                break;
            }
            number += 1;
        }
    }
    let volume = open(header, table, volumes, number)?;
    if table.major < 5 && record.offset == volume.data.len() as u64 {
        // Media without a filled cabinet: the stored bytes lie beside it under
        // the file's name, but with the length of the unpacked file. They are
        // padded, or cut inside the last empty block, to reach it.
        let path = loose_file(header, name)?;
        let bytes =
            std::fs::read(&path).or_else(|e| damaged(format!("{}: {e}", path.display())))?;
        let size = size.min(bytes.len() as u64);
        return Ok(at(&bytes, 0, size)?.to_vec());
    }
    // Nor does it flag a split: the volume then holds less than the whole
    // file. The last file of the set is not split, whatever its part says.
    let in_last = table.major <= 5
        && index == volume.last
        && index + 1 < table.files
        && volume.last_part.1 != size;
    let mut bytes = Vec::new();
    if record.flags & SPLIT == 0 && !in_last {
        bytes.extend_from_slice(at(&volume.data, record.offset, size)?);
    } else {
        loop {
            let volume = open(header, table, volumes, number)?;
            let (offset, part) = match bytes.is_empty() {
                true => volume.last_part,
                false => volume.first_part,
            };
            if part == 0 || part > size - bytes.len() as u64 {
                return damaged("a split file does not add up to its size");
            }
            bytes.extend_from_slice(at(&volume.data, offset, part)?);
            if bytes.len() as u64 == size {
                break;
            }
            number += 1;
        }
    }
    if record.flags & OBFUSCATED != 0 {
        for (seed, byte) in (0..0x47).cycle().zip(&mut bytes) {
            *byte = (*byte ^ 0xd5).rotate_right(2).wrapping_sub(seed);
        }
    }
    Ok(bytes)
}

fn open<'v>(
    header: &Path,
    table: &Header<'_>,
    volumes: &'v mut Vec<Volume>,
    number: usize,
) -> Result<&'v Volume> {
    if number == 0 {
        return damaged("volume 0");
    }
    while volumes.len() < number {
        let path = entry(
            &folder_of(header),
            &format!("data{}.cab", volumes.len() + 1),
        );
        volumes.push(Volume::open(&path, table.major)?);
    }
    Ok(&volumes[number - 1])
}

/// The loose file for `name`, which came from the table: plain path parts only.
fn loose_file(header: &Path, name: &str) -> Result<PathBuf> {
    let mut path = folder_of(header);
    for part in name.split(['\\', '/']).filter(|part| !part.is_empty()) {
        if part == "." || part == ".." || part.contains(':') {
            return damaged(format!("unsafe name {name:?}"));
        }
        path = entry(&path, part);
    }
    Ok(path)
}

fn folder_of(header: &Path) -> PathBuf {
    let folder = header.parent().filter(|p| !p.as_os_str().is_empty());
    folder.unwrap_or(Path::new(".")).to_path_buf()
}

/// The entry of `folder` with that name, whatever its case.
fn entry(folder: &Path, name: &str) -> PathBuf {
    let found = std::fs::read_dir(folder).ok().and_then(|entries| {
        entries
            .filter_map(|entry| entry.ok())
            .find(|entry| entry.file_name().eq_ignore_ascii_case(name))
    });
    found.map_or_else(|| folder.join(name), |entry| entry.path())
}

/// A u16 length and that many bytes of raw Deflate, repeated. Each chunk is a
/// stream of its own.
///
/// Some sets from before version 5 leave the lengths out. Each chunk then ends
/// with the empty block of a flush, so together they are one valid stream.
/// The version word does not tell the two apart: two of unshield's test sets
/// have the same word and differ. The lengths do, when they fill the data.
fn inflate_chunks(stored: &[u8], expanded: u64, sink: &mut Sink) -> Result<Vec<u8>> {
    let mut lengths = Cursor::new(stored, 0);
    let mut old = false;
    while !old && lengths.pos < stored.len() as u64 {
        let length = lengths.u16().unwrap_or(0);
        old = length == 0 || lengths.take(u64::from(length)).is_err();
    }
    let mut row = Cursor::new(stored, 0);
    let mut body = Vec::new();
    while row.pos < stored.len() as u64 {
        let length = if old {
            stored.len() as u64
        } else {
            u64::from(row.u16()?)
        };
        let chunk = row.take(length)?;
        // A chunk is flushed, not finished, so the decoder may report an
        // unexpected end after the last byte. The declared size decides.
        let mut inflate = flate2::Decompress::new(false);
        let before = body.len();
        loop {
            sink.check_canceled()?;
            body.reserve(32 * 1024);
            let (read, wrote) = (inflate.total_in(), inflate.total_out());
            let input = &chunk[read as usize..];
            let status = inflate
                .decompress_vec(input, &mut body, flate2::FlushDecompress::None)
                .or_else(|e| damaged(format!("a Deflate chunk: {e}")))?;
            let idle = inflate.total_in() == read && inflate.total_out() == wrote;
            if body.len() as u64 > expanded {
                return damaged("more data than the record declares");
            }
            if status == flate2::Status::StreamEnd || idle {
                break;
            }
        }
        if body.len() == before {
            return damaged("an empty Deflate chunk");
        }
    }
    sink.decode(&body[..], Some(expanded))
}
