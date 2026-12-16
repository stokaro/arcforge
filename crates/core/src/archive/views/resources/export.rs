//! Generate only representations with an unambiguous layout. The source
//! entry and its data remain accessible if a conversion isn't possible.
use super::super::index::Piece;
use super::{ArchiveError, BTreeMap, FormatDetail, Index, Resource, le16, le32};

struct Export {
    suffix: &'static str,
    operation: &'static str,
    parts: Vec<Piece>,
    inputs: Vec<String>,
}
impl Export {
    fn text(operation: &'static str, value: String) -> Self {
        Self {
            suffix: "txt",
            operation,
            parts: vec![Piece::Ready(value.into_bytes())],
            inputs: Vec::new(),
        }
    }
}
type Images<'a> = BTreeMap<(u64, u64, u64), Option<&'a Resource>>;
type Conversion = Result<Option<Export>, ArchiveError>;

pub(super) fn convert(index: &mut Index<'_>, resources: &[Resource]) -> Result<(), ArchiveError> {
    let mut images = Images::new();
    for r in resources {
        index.check()?;
        if let Some(id) = r.name
            && matches!(r.kind, 1 | 3)
        {
            images
                .entry((r.kind, id, r.language))
                .and_modify(|v| *v = None)
                .or_insert(Some(r));
        }
    }
    for r in resources {
        index.check()?;
        let converted = match r.kind {
            2 => bitmap(index, r)?,
            6 => strings(index, r)?,
            12 | 14 => group(index, r, &images)?,
            16 => version(index, r)?,
            _ => continue,
        };
        let Some(export) = converted else {
            index.warnings.push(format!(
                "Entry {} is available as raw data only. Its resource layout cannot be converted.",
                r.entry
            ));
            continue;
        };
        let mut details = vec![
            FormatDetail::new("Transformation", export.operation.into()),
            FormatDetail::new(
                "Original resource",
                format!("Entry {} at byte {}", r.entry, r.data.at),
            ),
        ];
        if !export.inputs.is_empty() {
            details.push(FormatDetail::new("Image entries", export.inputs.join(", ")))
        }
        index.add(
            format!("Converted/{}.{}", r.path, export.suffix),
            r.path.as_bytes(),
            r.record,
            export.parts,
            details,
        )?;
    }
    Ok(())
}

fn bitmap(index: &mut Index<'_>, r: &Resource) -> Conversion {
    let span = r.data;
    if span.len < 40 || span.len > u64::from(u32::MAX) - 14 {
        return Ok(None);
    }
    let b = index.read(span.part(0, 40)?)?;
    let header = le32(&b, 0);
    let depth = le16(&b, 14);
    let compression = le32(&b, 16);
    if !matches!(header, 40 | 52 | 56 | 108 | 124)
        || le16(&b, 12) != 1
        || !matches!(depth, 1 | 4 | 8 | 16 | 24 | 32)
        || !(compression == 0 || compression == 3 && matches!(depth, 16 | 32))
    {
        return Ok(None);
    }
    let colors = match le32(&b, 32) {
        0 if depth <= 8 => 1u64 << depth,
        n => n,
    };
    let masks = if compression == 3 && header == 40 {
        12
    } else {
        0
    };
    let offset = header + 4 * colors + masks;
    let width = le32(&b, 4);
    let height = (le32(&b, 8) as i32).unsigned_abs() as u64;
    let stride = (width * depth).div_ceil(32) * 4;
    if height == 0
        || width == 0
        || width > i32::MAX as u64
        || height > span.len.saturating_sub(offset) / stride
    {
        return Ok(None);
    }
    let mut out = b"BM".to_vec();
    out.extend(((span.len + 14) as u32).to_le_bytes());
    out.extend([0; 4]);
    out.extend(((offset + 14) as u32).to_le_bytes());
    Ok(Some(Export {
        suffix: "bmp",
        operation: "BMP file header plus original bitmap",
        parts: vec![Piece::Ready(out), Piece::Source(span)],
        inputs: Vec::new(),
    }))
}

fn strings(index: &mut Index<'_>, r: &Resource) -> Conversion {
    let Some(block @ 1..=4096) = r.name else {
        return Ok(None);
    };
    if r.data.len > 16 * (2 + u64::from(u16::MAX) * 2) {
        return Ok(None);
    }
    let b = index.read(r.data)?;
    let mut rest = b.as_slice();
    let mut text = String::new();
    for i in 0..16 {
        if rest.len() < 2 {
            return Ok(None);
        }
        let len = le16(rest, 0) as usize * 2;
        let Some((bytes, tail)) = rest[2..].split_at_checked(len) else {
            return Ok(None);
        };
        rest = tail;
        if len == 0 {
            continue;
        }
        let mut value = String::new();
        for ch in char::decode_utf16(
            bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| u16::from_le_bytes(*b)),
        ) {
            let Ok(ch) = ch else { return Ok(None) };
            value.push(ch);
        }
        let id = (block - 1) * 16 + i;
        text.push_str(&format!("{id}\t{value:?}\n"));
    }
    if !rest.is_empty() {
        return Ok(None);
    }
    Ok(Some(Export::text(
        "UTF-16 string table to numbered UTF-8 text",
        text,
    )))
}

fn version(index: &mut Index<'_>, r: &Resource) -> Conversion {
    if r.data.len < 92 {
        return Ok(None);
    }
    let b = index.read(r.data.part(0, 92)?)?;
    let key = "VS_VERSION_INFO\0"
        .encode_utf16()
        .flat_map(u16::to_le_bytes);
    if !(92..=r.data.len).contains(&le16(&b, 0))
        || le16(&b, 2) != 52
        || le16(&b, 4) != 0
        || !key.eq(b[6..38].iter().copied())
        || le32(&b, 40) != 0xfeef04bd
    {
        return Ok(None);
    }
    let number = |i: usize| {
        format!(
            "{}.{}.{}.{}",
            le16(&b, i + 2),
            le16(&b, i),
            le16(&b, i + 6),
            le16(&b, i + 4)
        )
    };
    Ok(Some(Export::text(
        "Fixed version fields to UTF-8 text",
        format!(
            "File version {}\nProduct version {}\n",
            number(48),
            number(56)
        ),
    )))
}

fn group(index: &mut Index<'_>, r: &Resource, images: &Images<'_>) -> Conversion {
    if r.data.len < 6 {
        return Ok(None);
    }
    let cursor = r.kind == 12;
    let h = index.read(r.data.part(0, 6)?)?;
    let count = le16(&h, 4);
    if le16(&h, 0) != 0
        || le16(&h, 2) != if cursor { 2 } else { 1 }
        || count == 0
        || r.data.len != 6 + count * 14
    {
        return Ok(None);
    }
    let mut offset = 6 + count * 16;
    index.retain(128 * count)?;
    let mut parts = vec![Piece::Ready(Vec::new())];
    let mut inputs = Vec::new();
    let mut header = h;
    for i in 0..count {
        let item = index.read(r.data.part(6 + i * 14, 14)?)?;
        let id = le16(&item, 12);
        let kind = if cursor { 1 } else { 3 };
        let Some(Some(image)) = images.get(&(kind, id, r.language)) else {
            return Ok(None);
        };
        if image.data.len == 0 || image.data.len != le32(&item, 8) {
            return Ok(None);
        }
        let data = if cursor {
            let width = le16(&item, 0);
            let height = le16(&item, 2);
            if !(1..=256).contains(&width)
                || !(2..=512).contains(&height)
                || !height.is_multiple_of(2)
                || image.data.len <= 4
            {
                return Ok(None);
            }
            header.extend([width as u8, (height / 2) as u8, 0, 0]);
            header.extend(index.read(image.data.part(0, 4)?)?);
            image.data.part(4, image.data.len - 4)?
        } else {
            header.extend_from_slice(&item[..8]);
            image.data
        };
        if offset + data.len > u32::MAX as u64 {
            return Ok(None);
        }
        header.extend((data.len as u32).to_le_bytes());
        header.extend((offset as u32).to_le_bytes());
        offset += data.len;
        parts.push(Piece::Source(data));
        inputs.push(image.entry.to_string());
    }
    parts[0] = Piece::Ready(header);
    let (suffix, operation) = if cursor {
        (
            "cur",
            "CUR directory with original hotspots and cursor images",
        )
    } else {
        ("ico", "ICO directory with original icon images")
    };
    Ok(Some(Export {
        suffix,
        operation,
        parts,
        inputs,
    }))
}
