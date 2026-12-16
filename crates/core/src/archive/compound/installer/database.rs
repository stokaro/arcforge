//! Windows Installer's column-major tables. Only the tables used for the
//! static view are decoded. Other tables are available as original streams.
use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::super::layout::{short, word};
use super::{Context, invalid, unsupported};
use crate::archive::{ArchiveError, FilenameEncoding, names};

pub(super) const VIEWS: &[&str] = &[
    "Registry",
    "ServiceInstall",
    "ServiceControl",
    "Environment",
    "Shortcut",
    "CustomAction",
];
const STRUCTURE: &[&str] = &["File", "Directory", "Component", "Media", "ModuleSignature"];

const ALPHABET: &[u8; 64] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz._";

/// A pair packs the first character into the low six bits. A table has an
/// extra prefix, so an ordinary stream called File cannot stand in for it.
pub(super) fn stream_name(raw: &[u8]) -> Result<(bool, String), ArchiveError> {
    let mut name = String::new();
    let mut table = false;
    for (i, c) in char::decode_utf16(raw.as_chunks::<2>().0.iter().map(|p| short(p, 0))).enumerate()
    {
        let c = c.map_err(|_| invalid("unpaired surrogate in an installer stream name"))?;
        match c as u32 {
            0x4840 if i == 0 => table = true,
            0x3800..=0x47ff => {
                let pair = c as usize - 0x3800;
                name.push(ALPHABET[pair & 63] as char);
                name.push(ALPHABET[pair >> 6] as char);
            }
            0x4800..=0x483f => name.push(ALPHABET[c as usize - 0x4800] as char),
            _ => name.push(c),
        }
    }
    Ok((table, name))
}

struct Pool {
    width: usize,
    strings: Vec<Option<String>>,
}

impl Pool {
    fn parse(cx: &mut Context<'_>, pool: &[u8], data: &[u8]) -> Result<Self, ArchiveError> {
        let (records, extra) = pool.as_chunks::<4>();
        let Some((header, records)) = records.split_first() else {
            return Err(invalid("missing string pool header"));
        };
        if !extra.is_empty() {
            return Err(invalid("partial string pool record"));
        }
        let flags = word(header, 0);
        let width = if flags >> 31 == 1 { 3 } else { 2 };
        let encoding = match flags & 0x7fff_ffff {
            0 | 1252 => FilenameEncoding::Windows1252,
            1251 => FilenameEncoding::Windows1251,
            65001 => FilenameEncoding::Utf8,
            932 => FilenameEncoding::ShiftJis,
            936 => FilenameEncoding::Gbk,
            949 => FilenameEncoding::EucKr,
            950 => FilenameEncoding::Big5,
            code => return Err(unsupported(&format!("string code page {code}"))),
        };
        if records.len() > 0xff_ffff {
            return Err(invalid("too many string pool records"));
        }
        cx.charge(
            records.len() as u64 * size_of::<Option<String>>() as u64 + data.len() as u64 * 3,
        )?;
        let mut strings = Vec::new();
        let mut offset = 0usize;
        let mut records = records.iter();
        while let Some(record) = records.next() {
            cx.check()?;
            let n = usize::from(short(record, 0));
            let refs = short(record, 2);
            if n == 0 && refs == 0 {
                strings.push(None);
                continue;
            }
            let len = if n == 0 {
                let next = records
                    .next()
                    .ok_or_else(|| invalid("missing long string length"))?;
                (usize::from(refs) << 16) | usize::from(short(next, 0))
            } else {
                n
            };
            let end = offset
                .checked_add(len)
                .filter(|end| *end <= data.len())
                .ok_or_else(|| invalid("string extends past _StringData"))?;
            let text = names::decode(&data[offset..end], encoding)
                .filter(|s| !s.contains('\0'))
                .ok_or_else(|| invalid("invalid installer string"))?;
            strings.push(Some(text));
            offset = end;
        }
        if offset != data.len() {
            return Err(invalid("unused bytes in _StringData"));
        }
        Ok(Self { width, strings })
    }

    fn get(&self, id: usize) -> Result<&str, ArchiveError> {
        id.checked_sub(1)
            .and_then(|i| self.strings.get(i))
            .and_then(Option::as_deref)
            .ok_or_else(|| invalid(&format!("invalid string reference {id}")))
    }

    fn reference(&self, cell: &[u8]) -> Result<&str, ArchiveError> {
        self.get(raw(cell) as usize)
    }
}

fn raw(cell: &[u8]) -> u32 {
    cell.iter().rev().fold(0, |v, b| (v << 8) | u32::from(*b))
}

#[derive(Clone, Copy)]
enum Kind {
    Text,
    Short,
    Long,
}

struct Column<'a> {
    name: &'a str,
    kind: Kind,
    size: usize,
    nullable: bool,
}

impl<'a> Column<'a> {
    fn from_type(name: &'a str, bits: u16, refs: usize) -> Result<Self, ArchiveError> {
        // Only ordinary stored columns are interpreted here. Binary object
        // columns refer to separate streams, not to the string pool.
        let (kind, size) = match (bits & 0x0900, bits & 0xff) {
            (0x900, _) if bits & 0x0fff != 0x0900 => (Kind::Text, refs),
            (0x100, 2) => (Kind::Short, 2),
            (0x100, 4) => (Kind::Long, 4),
            _ => return Err(unsupported(&format!("column type 0x{bits:04x} for {name}"))),
        };
        Ok(Self {
            name,
            kind,
            size,
            nullable: bits & 0x1000 != 0,
        })
    }

    fn value(
        &self,
        cx: &mut Context<'_>,
        pool: &Pool,
        bytes: &[u8],
    ) -> Result<Value, ArchiveError> {
        let bits = raw(bytes);
        if bits == 0 {
            if !self.nullable {
                return Err(invalid(&format!("null in required column {}", self.name)));
            }
            return Ok(Value::Null);
        }
        Ok(match self.kind {
            Kind::Text => {
                let text = pool.reference(bytes)?;
                cx.charge(text.len() as u64)?;
                Value::String(text.to_owned())
            }
            Kind::Short => Value::from((bits as u16 ^ 0x8000) as i16),
            Kind::Long => Value::from((bits ^ 0x8000_0000) as i32),
        })
    }
}

pub(super) type Row = BTreeMap<String, Value>;
pub(super) type Tables = BTreeMap<String, Vec<Row>>;

fn table<'a>(
    cx: &mut Context<'_>,
    pool: &Pool,
    name: &str,
    schema: &BTreeMap<u16, Column<'a>>,
) -> Result<Vec<Row>, ArchiveError> {
    if schema.is_empty() || schema.keys().copied().ne(1..=schema.len() as u16) {
        return Err(invalid(&format!(
            "missing or nonconsecutive columns in {name}"
        )));
    }
    let bytes = cx.table(name)?.unwrap_or_default();
    let width: usize = schema.values().map(|col| col.size).sum();
    if !bytes.len().is_multiple_of(width) {
        return Err(invalid(&format!("partial row in {name}")));
    }
    let count = bytes.len() / width;
    let mut rows = Vec::new();
    let cost: u64 = schema.values().map(|col| 192 + col.name.len() as u64).sum();
    cx.charge(cost.saturating_mul(count as u64))?;
    for row in 0..count {
        cx.check()?;
        let mut fields = Row::new();
        let mut base = 0;
        for col in schema.values() {
            let at = base + col.size * row;
            let value = col.value(cx, pool, &bytes[at..at + col.size])?;
            if fields.insert(col.name.to_owned(), value).is_some() {
                return Err(invalid(&format!("duplicate column in {name}")));
            }
            base += col.size * count;
        }
        rows.push(fields)
    }
    Ok(rows)
}

pub(super) fn parse(cx: &mut Context<'_>) -> Result<Tables, ArchiveError> {
    let pool_bytes = cx.required("_StringPool")?;
    let data = cx.required("_StringData")?;
    let pool = Pool::parse(cx, &pool_bytes, &data)?;
    let names = cx.required("_Tables")?;
    if !names.len().is_multiple_of(pool.width) {
        return Err(invalid("partial _Tables row"));
    }
    let mut present = BTreeSet::new();
    for cell in names.chunks_exact(pool.width) {
        cx.check()?;
        let name = pool.reference(cell)?;
        if name.len() > 128 || !present.insert(name) {
            return Err(invalid("invalid or duplicate table name"));
        }
        cx.charge(64)?;
    }
    let columns = cx.required("_Columns")?;
    let width = pool.width * 2 + 4;
    if !columns.len().is_multiple_of(width) {
        return Err(invalid("partial _Columns row"));
    }
    let n = columns.len() / width;
    let mut schemas = BTreeMap::<_, BTreeMap<u16, Column>>::new();
    let r = pool.width;
    for i in 0..n {
        cx.check()?;
        let name = pool.reference(&columns[i * r..i * r + r])?;
        if !present.contains(name) {
            return Err(invalid("column names an unknown table"));
        }
        if !STRUCTURE.contains(&name) && !VIEWS.contains(&name) {
            continue;
        }
        let num = short(&columns, n * r + 2 * i) ^ 0x8000;
        let base = n * (r + 2) + i * r;
        let field = pool.reference(&columns[base..base + r])?;
        if !(1..=64).contains(&num) || field.len() > 128 {
            return Err(invalid("invalid column number or name"));
        }
        let bits = short(&columns, n * (width - 2) + 2 * i) ^ 0x8000;
        let col = Column::from_type(field, bits, r)?;
        if schemas.entry(name).or_default().insert(num, col).is_some() {
            return Err(invalid("duplicate column number"));
        }
    }
    let mut tables = Tables::new();
    for &name in STRUCTURE.iter().chain(VIEWS) {
        if present.contains(name) {
            let schema = schemas
                .get(name)
                .ok_or_else(|| invalid(&format!("missing {name} schema")))?;
            let rows = table(cx, &pool, name, schema)?;
            tables.insert(name.to_owned(), rows);
        }
    }
    Ok(tables)
}

/// Read PID_WORDCOUNT in the Summary Information property set. Its low
/// bits select short source names and the default compression of files.
pub(super) fn summary(bytes: &[u8]) -> Result<u32, ArchiveError> {
    const ID: &[u8] = &[
        0xe0, 0x85, 0x9f, 0xf2, 0xf9, 0x4f, 0x68, 0x10, 0xab, 0x91, 0x08, 0x00, 0x2b, 0x27, 0xb3,
        0xd9,
    ];
    if bytes.len() < 48 || short(bytes, 0) != 0xfffe || word(bytes, 24) != 1 || &bytes[28..44] != ID
    {
        return Err(unsupported("Summary Information property set"));
    }
    let base = word(bytes, 44) as usize;
    let section = bytes
        .get(base..)
        .filter(|s| base >= 48 && s.len() >= 8)
        .ok_or_else(|| invalid("summary section offset"))?;
    let length = word(section, 0) as usize;
    let section = section
        .get(..length)
        .filter(|s| s.len() >= 8)
        .ok_or_else(|| invalid("summary section length"))?;
    let count = word(section, 4) as usize;
    if count > (section.len() - 8) / 8 {
        return Err(invalid("summary property count"));
    }
    for i in 0..count {
        if word(section, 8 + 8 * i) == 15 {
            let offset = word(section, 12 + 8 * i) as usize;
            if offset < 8 + 8 * count || offset > section.len() - 8 || word(section, offset) != 3 {
                return Err(unsupported("Word Count summary property"));
            }
            return Ok(word(section, offset + 4));
        }
    }
    Ok(0)
}
