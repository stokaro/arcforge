//! PDB containers (MSF 7.00, MSF 2.00 and MSFZ 0) and the debug streams that
//! name source files. Paths and checksums describe sources; only an embedded
//! source stream holds one.

use crate::{Budget, Fields, Kind, Row, hex, portable_pdb};
use anyhow::{Result, anyhow, bail, ensure};
use std::collections::BTreeMap;
use std::io::Read;

const MSF7: &[u8] = b"Microsoft C/C++ MSF 7.00\r\n\x1aDS\0\0\0";
const MSF2: &[u8] = b"Microsoft C/C++ program database 2.00\r\n\x1aJG\0\0";
const MSFZ: &[u8] = b"Microsoft MSFZ Container\r\n\x1aALD\0\0";
const NIL: u32 = u32::MAX;

pub enum Container<'a> {
    /// Page size, then the length and pages of every stream that exists.
    Msf {
        data: &'a [u8],
        page: usize,
        streams: Vec<Option<(usize, Vec<u32>)>>,
    },
    Msfz {
        data: &'a [u8],
        chunks: Vec<[u64; 4]>,
        streams: Vec<Option<Vec<(u32, u64)>>>,
    },
}

impl<'a> Container<'a> {
    pub fn open(data: &'a [u8], budget: &mut Budget<'_>) -> Result<Self> {
        if data.starts_with(MSF7) {
            Self::msf7(data, budget)
        } else if data.starts_with(MSF2) {
            Self::msf2(data, budget)
        } else if data.starts_with(MSFZ) {
            Self::msfz(data, budget)
        } else {
            bail!("not an MSF or MSFZ container")
        }
    }

    pub fn len(&self) -> usize {
        match self {
            Self::Msf { streams, .. } => streams.len(),
            Self::Msfz { streams, .. } => streams.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn msf7(data: &'a [u8], budget: &mut Budget<'_>) -> Result<Self> {
        let page = page_size(data.le32(32)?)?;
        let (count, size) = (data.le32(40)?, data.le32(44)? as usize);
        let pages = size.div_ceil(page);
        // Every directory page is named by four bytes of a stored page, so a
        // declared size the file cannot back fails before anything is allocated.
        ensure!(
            size <= data.len() && size.is_multiple_of(4),
            "directory size {size}"
        );
        let (mut used, mut list) = (Used::new(data.len().div_ceil(page), count), Vec::new());
        for index in 0..(pages * 4).div_ceil(page) {
            let map = used.claim(data.le32(52 + 4 * index)?)?;
            let at = map as usize * page;
            for slot in 0..(pages - list.len()).min(page / 4) {
                budget.step()?;
                list.push(used.claim(data.le32(at + 4 * slot)?)?);
            }
        }
        let directory = gather(data, page, &list, size, budget)?;
        let total = directory.le32(0)? as usize;
        let mut sizes = Vec::new();
        for index in 0..total {
            budget.step()?;
            sizes.push(directory.le32(4 + 4 * index)?);
        }
        Self::msf_streams(
            data,
            page,
            &sizes,
            4 + 4 * total,
            4,
            &directory,
            used,
            budget,
        )
    }

    fn msf2(data: &'a [u8], budget: &mut Budget<'_>) -> Result<Self> {
        let page = page_size(data.le32(44)?)?;
        let (count, size) = (u32::from(data.le16(50)?), data.le32(52)? as usize);
        ensure!(size <= data.len(), "directory size {size}");
        let mut used = Used::new(data.len().div_ceil(page), count);
        let mut list = Vec::new();
        for index in 0..size.div_ceil(page) {
            // The list has to fit in the first page.
            ensure!(60 + 2 * index + 2 <= page, "directory size {size}");
            list.push(used.claim(u32::from(data.le16(60 + 2 * index)?))?);
        }
        let directory = gather(data, page, &list, size, budget)?;
        let total = usize::from(directory.le16(0)?);
        let mut sizes = Vec::new();
        for index in 0..total {
            sizes.push(directory.le32(4 + 8 * index)?);
        }
        Self::msf_streams(
            data,
            page,
            &sizes,
            4 + 8 * total,
            2,
            &directory,
            used,
            budget,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn msf_streams(
        data: &'a [u8],
        page: usize,
        sizes: &[u32],
        mut at: usize,
        width: usize,
        directory: &[u8],
        mut used: Used,
        budget: &mut Budget<'_>,
    ) -> Result<Self> {
        let mut streams = Vec::new();
        for (index, size) in sizes.iter().enumerate() {
            budget.step()?;
            if *size == NIL {
                streams.push(None);
                continue;
            }
            let count = (*size as usize).div_ceil(page);
            let numbers = directory.span(
                at,
                count
                    .checked_mul(width)
                    .ok_or_else(|| anyhow!("stream size"))?,
            )?;
            let mut pages = Vec::with_capacity(count);
            for number in numbers.chunks_exact(width) {
                let number = if width == 4 {
                    number.le32(0)?
                } else {
                    u32::from(number.le16(0)?)
                };
                // Stream 0 is the previous directory. Its pages are free again
                // and can belong to a newer stream.
                pages.push(if index == 0 {
                    number
                } else {
                    used.claim(number)?
                });
            }
            at += numbers.len();
            streams.push(Some((*size as usize, pages)));
        }
        Ok(Self::Msf {
            data,
            page,
            streams,
        })
    }

    fn msfz(data: &'a [u8], budget: &mut Budget<'_>) -> Result<Self> {
        ensure!(data.le64(32)? == 0, "MSFZ version {}", data.le64(32)?);
        let (at, table) = (
            usize::try_from(data.le64(40)?)?,
            usize::try_from(data.le64(48)?)?,
        );
        let [total, packing, packed, size, count, table_size] =
            [56, 60, 64, 68, 72, 76].map(|at| data.le32(at));
        let (count, stored) = (count? as usize, data.span(at, packed? as usize)?);
        let directory = inflate(packing?, stored, size?, budget)?;
        ensure!(
            Some(table_size? as usize) == count.checked_mul(20),
            "chunk table size"
        );
        let mut chunks = Vec::new();
        for entry in data.span(table, count * 20)?.as_chunks::<20>().0 {
            budget.step()?;
            chunks.push([
                entry.le64(0)?,
                entry.le32(8)?.into(),
                entry.le32(12)?.into(),
                entry.le32(16)?.into(),
            ]);
        }
        let (mut streams, mut at) = (Vec::new(), 0);
        for _ in 0..total? {
            budget.step()?;
            if directory.le32(at)? == NIL {
                at += 4;
                streams.push(None);
                continue;
            }
            let mut fragments = Vec::new();
            loop {
                budget.step()?;
                let size = directory.le32(at)?;
                at += 4;
                if size == 0 {
                    break;
                }
                fragments.push((size, directory.le64(at)?));
                at += 8;
            }
            streams.push(Some(fragments));
        }
        Ok(Self::Msfz {
            data,
            chunks,
            streams,
        })
    }

    /// The bytes of one stream, or `None` for a stream that does not exist.
    pub fn stream(&self, index: usize, budget: &mut Budget<'_>) -> Result<Option<Vec<u8>>> {
        match self {
            Self::Msf {
                data,
                page,
                streams,
            } => match streams.get(index) {
                Some(Some((size, pages))) => gather(data, *page, pages, *size, budget).map(Some),
                Some(None) => Ok(None),
                None => bail!("no stream {index}"),
            },
            Self::Msfz {
                data,
                chunks,
                streams,
            } => {
                let Some(fragments) = streams
                    .get(index)
                    .ok_or_else(|| anyhow!("no stream {index}"))?
                else {
                    return Ok(None);
                };
                let mut out = Vec::new();
                for (size, place) in fragments {
                    if place >> 63 == 0 {
                        let at = usize::try_from(place & ((1 << 48) - 1))?;
                        budget.take(u64::from(*size))?;
                        out.extend_from_slice(data.span(at, *size as usize)?);
                        continue;
                    }
                    // The chunks form one address space: go on into the next
                    // chunk while the fragment has bytes left.
                    let (mut chunk, mut skip) = (
                        (place >> 32 & 0x7FFF_FFFF) as usize,
                        (place & 0xFFFF_FFFF) as usize,
                    );
                    let mut left = *size as usize;
                    while left > 0 {
                        let [at, packing, packed, size] = *chunks
                            .get(chunk)
                            .ok_or_else(|| anyhow!("no chunk {chunk}"))?;
                        let stored = data.span(usize::try_from(at)?, packed as usize)?;
                        let plain = inflate(packing as u32, stored, size as u32, budget)?;
                        let part = plain
                            .get(skip..)
                            .ok_or_else(|| anyhow!("fragment starts past chunk {chunk}"))?;
                        let take = part.len().min(left);
                        ensure!(take > 0, "empty chunk {chunk}");
                        out.extend_from_slice(&part[..take]);
                        (left, skip, chunk) = (left - take, 0, chunk + 1);
                    }
                }
                Ok(Some(out))
            }
        }
    }
}

fn page_size(size: u32) -> Result<usize> {
    ensure!(
        size.is_power_of_two() && (256..=1 << 16).contains(&size),
        "page size {size}"
    );
    Ok(size as usize)
}

/// Pages that already have an owner. Two streams cannot share one.
struct Used {
    pages: Vec<bool>,
}

impl Used {
    fn new(stored: usize, declared: u32) -> Self {
        let mut pages = vec![false; stored.min(declared as usize)];
        pages.iter_mut().take(1).for_each(|p| *p = true);
        Self { pages }
    }
    fn claim(&mut self, page: u32) -> Result<u32> {
        let slot = self
            .pages
            .get_mut(page as usize)
            .ok_or_else(|| anyhow!("page {page} is outside the file"))?;
        ensure!(!std::mem::replace(slot, true), "page {page} is used twice");
        Ok(page)
    }
}

fn gather(
    data: &[u8],
    page: usize,
    pages: &[u32],
    size: usize,
    budget: &mut Budget<'_>,
) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    for number in pages {
        let take = page.min(size - out.len());
        budget.take(take as u64)?;
        out.extend_from_slice(data.span(*number as usize * page, take)?);
    }
    ensure!(
        out.len() == size,
        "stream has {} of {size} bytes",
        out.len()
    );
    Ok(out)
}

fn inflate(packing: u32, stored: &[u8], size: u32, budget: &mut Budget<'_>) -> Result<Vec<u8>> {
    let limit = u64::from(size) + 1;
    let data = match packing {
        0 => budget.copy(stored)?,
        1 => budget.read(
            ruzstd::decoding::StreamingDecoder::new(stored)
                .map_err(|e| anyhow!("{e}"))?
                .take(limit),
        )?,
        2 => budget.read(flate2::read::DeflateDecoder::new(stored).take(limit))?,
        other => bail!("compression {other}"),
    };
    ensure!(
        data.len() as u64 == u64::from(size),
        "unpacked {} of {size} bytes",
        data.len()
    );
    Ok(data)
}

/// A serialized hash table: sizes, two bit vectors, then pairs. Returns the
/// keys with the offset of each value of `width` bytes.
fn table(data: &[u8], mut at: usize, width: usize) -> Result<(Vec<(u32, usize)>, usize)> {
    let (count, mut pairs) = (data.le32(at)? as usize, Vec::new());
    at += 8;
    for _ in 0..2 {
        let words = data.le32(at)? as usize;
        data.span(
            at + 4,
            words.checked_mul(4).ok_or_else(|| anyhow!("bit vector"))?,
        )?;
        at += 4 + 4 * words;
    }
    for _ in 0..count {
        data.span(at, 4 + width)?;
        pairs.push((data.le32(at)?, at + 4));
        at += 4 + width;
    }
    Ok((pairs, at))
}

pub fn read(data: &[u8], budget: &mut Budget<'_>) -> Result<Vec<Row>> {
    if data.starts_with(b"BSJB") {
        return portable_pdb::read(data, budget);
    }
    let file = Container::open(data, budget)?;
    let mut named = BTreeMap::new();
    if file.len() > 1
        && let Some(info) = file.stream(1, budget)?
        && info.len() > 28
    {
        let names = info.span(32, info.le32(28)? as usize)?;
        for (key, value) in table(&info, 32 + names.len(), 4)?.0 {
            named.insert(names.text(key as usize)?, info.le32(value)? as usize);
        }
    }
    let label = |index: usize| match index {
        0 => "old directory".into(),
        1 => "PDB info".into(),
        2 => "TPI".into(),
        3 => "DBI".into(),
        4 => "IPI".into(),
        _ => named
            .iter()
            .find(|(_, i)| **i == index)
            .map(|(n, _)| n.clone())
            .unwrap_or_default(),
    };
    let mut rows = Vec::new();
    for index in 0..file.len() {
        if let Some(bytes) = file.stream(index, budget)? {
            rows.push(
                Row::new(
                    Kind::Raw,
                    format!("stream {index}"),
                    format!("{index:04}.bin"),
                    bytes,
                )
                .note(label(index)),
            );
        }
    }
    let strings = match named.get("/names") {
        Some(index) => file.stream(*index, budget)?.unwrap_or_default(),
        None => vec![],
    };
    let name = |offset: u32| strings.get(12..).unwrap_or_default().text(offset as usize);
    if let Some(dbi) = (file.len() > 3)
        .then(|| file.stream(3, budget))
        .transpose()?
        .flatten()
    {
        modules(&file, &dbi, &name, &mut rows, budget)?;
    }
    if let Some(index) = named.get("/src/headerblock")
        && let Some(block) = file.stream(*index, budget)?
        && !block.is_empty()
    {
        ensure!(block.le32(0)? == 19_980_827, "source header version");
        for (_, at) in table(&block, 64, 40)?.0 {
            let (crc, size) = (block.le32(at + 8)?, block.le32(at + 12)?);
            let (path, key) = (name(block.le32(at + 16)?)?, name(block.le32(at + 24)?)?);
            let packing = block.span(at + 28, 1)?[0];
            let stream = format!("/src/files/{}", key.to_lowercase());
            let Some(index) = named.get(&stream) else {
                bail!("no stream {stream}")
            };
            let stored = file.stream(*index, budget)?.unwrap_or_default();
            ensure!(
                stored.len() == size as usize,
                "source has {} of {size} bytes",
                stored.len()
            );
            // CRC-32 from a zero state without the final inversion. Four 0xFF
            // bytes bring the usual starting state to zero.
            let mut sum = flate2::Crc::new();
            sum.update(&[0xFF; 4]);
            sum.update(&stored);
            let check = if !sum.sum() == crc {
                "CRC ok"
            } else {
                "CRC field does not match"
            };
            let source = format!("stream {index}");
            rows.push(match packing {
                0 => Row::new(Kind::Raw, source, path, stored)
                    .note(format!("embedded source, {check}")),
                // Written by the .NET compilers: a document record, then the source.
                // Most records hold the hash alone, so the stream's name does
                // not prove that a source is embedded.
                101 if stored.le32(68)? == 0 => {
                    let hash = hex(stored.span(72, stored.le32(64)? as usize)?);
                    Row::new(Kind::Note, source, path, vec![])
                        .note(format!("document record without a source, hash {hash}"))
                }
                101 => {
                    let (sum, size) = (stored.le32(64)? as usize, stored.le32(68)? as usize);
                    let hash = hex(stored.span(72, sum)?);
                    let text = portable_pdb::embedded(stored.span(72 + sum, size)?, budget)?;
                    Row::new(Kind::Unpacked, source, path, text)
                        .note(format!("embedded source, {check}, document hash {hash}"))
                }
                other => Row::new(Kind::Raw, source, path, stored)
                    .note(format!("source compression {other} not read")),
            });
        }
    }
    Ok(rows)
}

fn modules(
    file: &Container<'_>,
    dbi: &[u8],
    name: &dyn Fn(u32) -> Result<String>,
    rows: &mut Vec<Row>,
    budget: &mut Budget<'_>,
) -> Result<()> {
    if dbi.len() < 64 {
        return Ok(());
    }
    let list = dbi.span(64, dbi.le32(24)? as usize)?;
    let (mut at, mut index) = (0, 0);
    while at < list.len() {
        budget.step()?;
        let (stream, symbols) = (list.le16(at + 34)?, list.le32(at + 36)? as usize);
        let (old, lines) = (list.le32(at + 40)? as usize, list.le32(at + 44)? as usize);
        let module = list.text(at + 64)?;
        let object = list.text(at + 64 + module.len() + 1)?;
        at = (at + 64 + module.len() + object.len() + 2).next_multiple_of(4);
        rows.push(
            Row::new(Kind::Note, format!("module {index}"), module, vec![])
                .note(format!("object {object}")),
        );
        if stream != u16::MAX && lines > 0 {
            let data = file
                .stream(usize::from(stream), budget)?
                .unwrap_or_default();
            let start = symbols
                .checked_add(old)
                .ok_or_else(|| anyhow!("module stream"))?;
            checksums(data.span(start, lines)?, index, name, rows, budget)?;
        }
        index += 1;
    }
    Ok(())
}

/// The file checksums among the C13 line data of one module.
fn checksums(
    lines: &[u8],
    module: usize,
    name: &dyn Fn(u32) -> Result<String>,
    rows: &mut Vec<Row>,
    budget: &mut Budget<'_>,
) -> Result<()> {
    let mut at = 0;
    while at + 8 <= lines.len() {
        budget.step()?;
        let (kind, size) = (lines.le32(at)?, lines.le32(at + 4)? as usize);
        let part = lines.span(at + 8, size)?;
        at += 8 + size.next_multiple_of(4);
        let mut record = 0;
        while kind == 0xF4 && record + 6 <= part.len() {
            budget.step()?;
            let (length, method) = (usize::from(part[record + 4]), part[record + 5]);
            let method = match method {
                0 => "no checksum",
                1 => "MD5",
                2 => "SHA-1",
                3 => "SHA-256",
                _ => "unknown checksum",
            };
            let sum = hex(part.span(record + 6, length)?);
            let path = name(part.le32(record)?)?;
            rows.push(
                Row::new(Kind::Note, format!("module {module}"), path, vec![])
                    .note(format!("source path, {method} {sum}")),
            );
            record += (6 + length).next_multiple_of(4);
        }
    }
    Ok(())
}

/// Stream hashes through ms-pdb, for comparison.
pub fn microsoft(path: &std::path::Path) -> Result<Vec<String>> {
    use ms_pdb::{RandomAccessFile, container::Container as Theirs, msf::Msf, msfz::Msfz};
    let mut head = [0; 32];
    std::fs::File::open(path)?.read_exact(&mut head)?;
    let file = match head.starts_with(MSFZ) {
        true => Theirs::Msfz(Msfz::from_file(RandomAccessFile::open(path)?)?),
        false => Theirs::Msf(Msf::open_with_file(RandomAccessFile::open(path)?)?),
    };
    (0..file.num_streams())
        .map(|i| {
            if file.is_stream_valid(i) {
                Ok(crate::sha256(&file.read_stream_to_vec(i)?))
            } else {
                Ok("nil".into())
            }
        })
        .collect()
}

/// Stream hashes through pdb2, for comparison.
pub fn pdb2(path: &std::path::Path) -> Result<Vec<String>> {
    let mut file = pdb2::PDB::open(std::fs::File::open(path)?)?;
    let mut out = Vec::new();
    for index in 0..u16::MAX {
        match file.raw_stream(pdb2::StreamIndex(index)) {
            Ok(Some(stream)) => out.push(crate::sha256(stream.as_slice())),
            Ok(None) => out.push("nil".into()),
            Err(pdb2::Error::StreamNotFound(_)) => break,
            Err(error) => return Err(error.into()),
        }
    }
    Ok(out)
}
