//! Portable PDB: ECMA-335 metadata with debug tables, not an MSF container.

use crate::{Budget, Fields, Kind, Row, hex};
use anyhow::{Result, anyhow, bail, ensure};
use std::collections::BTreeMap;

const EMBEDDED_SOURCE: &str = "0e8a571b-6926-466e-b4ad-8ab04611f5fe";
const SOURCE_LINK: &str = "cc110556-a091-4d38-9fec-25ab9a351a6a";
const SHA1: &str = "ff1816ec-aa5e-4d10-87f7-6f4963833460";
const SHA256: &str = "8829d00f-11b8-4213-878b-770e8597ac16";

/// The tables a HasCustomDebugInformation index can name.
const PARENTS: [usize; 27] = [
    6, 4, 1, 2, 8, 9, 10, 0, 14, 23, 20, 17, 26, 27, 32, 35, 38, 39, 40, 42, 44, 43, 0x30, 0x32,
    0x33, 0x34, 0x35,
];

fn guid(b: &[u8]) -> String {
    let h = |r: &[usize]| {
        r.iter()
            .map(|i| format!("{:02x}", b[*i]))
            .collect::<String>()
    };
    format!(
        "{}-{}-{}-{}-{}",
        h(&[3, 2, 1, 0]),
        h(&[5, 4]),
        h(&[7, 6]),
        h(&[8, 9]),
        hex(&b[10..16])
    )
}

/// A length or index in the compressed form of ECMA-335 II.23.2, and its size.
fn packed(data: &[u8], at: usize) -> Result<(usize, usize)> {
    let first = data.span(at, 1)?[0];
    Ok(match first {
        0..0x80 => (first.into(), 1),
        0x80..0xC0 => (
            usize::from(first & 0x3F) << 8 | usize::from(data.span(at, 2)?[1]),
            2,
        ),
        0xC0..0xE0 => (
            u32::from_be_bytes(data.span(at, 4)?.try_into()?) as usize & 0x1FFF_FFFF,
            4,
        ),
        _ => bail!("bad compressed integer"),
    })
}

fn blob(heap: &[u8], at: usize) -> Result<&[u8]> {
    let (size, width) = packed(heap, at)?;
    heap.span(at + width, size)
}

/// An embedded source: a four-byte size, zero for stored text, then raw Deflate.
pub fn embedded(data: &[u8], budget: &mut Budget<'_>) -> Result<Vec<u8>> {
    let size = data.le32(0)? as usize;
    if size == 0 {
        return budget.copy(&data[4..]);
    }
    use std::io::Read;
    let text = budget.read(flate2::read::DeflateDecoder::new(&data[4..]).take(size as u64 + 1))?;
    ensure!(
        text.len() == size,
        "source has {} of {size} bytes",
        text.len()
    );
    Ok(text)
}

pub fn read(data: &[u8], budget: &mut Budget<'_>) -> Result<Vec<Row>> {
    ensure!(data.starts_with(b"BSJB"), "not portable PDB metadata");
    let mut at = 16 + data.le32(12)? as usize;
    let count = data.le16(at + 2)?;
    at += 4;
    let (mut heaps, mut rows) = (BTreeMap::new(), Vec::new());
    for _ in 0..count {
        budget.step()?;
        let (start, size) = (data.le32(at)? as usize, data.le32(at + 4)? as usize);
        let name = data.text(at + 8)?;
        at += 8 + (name.len() + 1).next_multiple_of(4);
        let heap = data.span(start, size)?;
        rows.push(Row::new(
            Kind::Raw,
            name.clone(),
            name.clone(),
            budget.copy(heap)?,
        ));
        heaps.insert(name, heap);
    }
    let heap = |name: &str| heaps.get(name).copied().unwrap_or_default();
    let (pdb, blobs, guids, tables) = (heap("#Pdb"), heap("#Blob"), heap("#GUID"), heap("#~"));
    ensure!(!pdb.is_empty(), "metadata without a #Pdb stream");
    let mut counts = [0_usize; 64];
    let mut fill = |from: &[u8], mask: u64, mut at: usize| -> Result<usize> {
        for (index, count) in counts
            .iter_mut()
            .enumerate()
            .filter(|(i, _)| mask >> i & 1 == 1)
        {
            let _ = index;
            *count = from.le32(at)? as usize;
            at += 4;
        }
        Ok(at)
    };
    fill(pdb, pdb.le64(24)?, 32)?;
    let sizes = tables.span(6, 1)?[0];
    let mask = tables.le64(8)?;
    ensure!(
        mask & ((1 << 0x30) - 1) == 0 && mask >> 0x38 == 0,
        "unexpected tables {mask:#x}"
    );
    let mut at = fill(tables, mask, 24)?;
    let (text, guid_, blob_) = (
        2 + 2 * usize::from(sizes & 1),
        2 + (sizes & 2) as usize,
        2 + (sizes >> 1 & 2) as usize,
    );
    let row = |table: usize| if counts[table] < 1 << 16 { 2 } else { 4 };
    let parent = if PARENTS.iter().all(|t| counts[*t] < 1 << 11) {
        2
    } else {
        4
    };
    let widths = [
        2 * blob_ + 2 * guid_,
        row(0x30) + blob_,
        row(6) + row(0x35) + row(0x33) + row(0x34) + 8,
        4 + text,
        text + blob_,
        row(0x35) + blob_,
        2 * row(6),
        parent + guid_ + blob_,
    ];
    let index = |at: usize, width: usize| {
        if width == 2 {
            tables.le16(at).map(usize::from)
        } else {
            tables.le32(at).map(|v| v as usize)
        }
    };
    let id = |number: usize| match number {
        0 => Ok(String::new()),
        n => guids.span((n - 1) * 16, 16).map(guid),
    };
    let mut documents = Vec::new();
    for (number, width) in widths.into_iter().enumerate() {
        let table = 0x30 + number;
        for line in 0..counts[table] {
            budget.step()?;
            tables.span(at, width)?;
            if table == 0x30 {
                let path = path(blobs, blob(blobs, index(at, blob_)?)?)?;
                let method = id(index(at + blob_, guid_)?)?;
                let method = match method.as_str() {
                    "" => "no checksum",
                    SHA1 => "SHA-1",
                    SHA256 => "SHA-256",
                    other => other,
                };
                let hash = hex(blob(blobs, index(at + blob_ + guid_, blob_)?)?);
                rows.push(
                    Row::new(
                        Kind::Note,
                        format!("document {}", line + 1),
                        path.clone(),
                        vec![],
                    )
                    .note(format!("source path, {method} {hash}")),
                );
                documents.push(path);
            }
            if table == 0x37 {
                let (kind, value) = (
                    id(index(at + parent, guid_)?)?,
                    blob(blobs, index(at + parent + guid_, blob_)?)?,
                );
                let source = format!("custom debug information {}", line + 1);
                if kind == EMBEDDED_SOURCE {
                    let owner = index(at, parent)?;
                    ensure!(owner & 31 == 22, "embedded source without a document");
                    let name = documents
                        .get((owner >> 5).wrapping_sub(1))
                        .ok_or_else(|| anyhow!("no document"))?;
                    rows.push(
                        Row::new(
                            Kind::Unpacked,
                            source,
                            name.clone(),
                            embedded(value, budget)?,
                        )
                        .note("embedded source"),
                    );
                } else if kind == SOURCE_LINK {
                    rows.push(
                        Row::new(Kind::Raw, source, "sourcelink.json", budget.copy(value)?)
                            .note("Source Link, not fetched"),
                    );
                }
            }
            at += width;
        }
    }
    Ok(rows)
}

/// A document name: a separator, then blob indexes of its parts.
fn path(heap: &[u8], name: &[u8]) -> Result<String> {
    let separator = name
        .first()
        .filter(|b| **b != 0)
        .map(|b| char::from(*b).to_string())
        .unwrap_or_default();
    let (mut at, mut parts) = (1, Vec::new());
    while at < name.len() {
        let (index, width) = packed(name, at)?;
        at += width;
        parts.push(String::from_utf8_lossy(blob(heap, index)?).into_owned());
        ensure!(
            parts.iter().map(String::len).sum::<usize>() <= 1 << 16,
            "document name is too long"
        );
    }
    Ok(parts.join(&separator))
}
