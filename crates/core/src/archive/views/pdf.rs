//! Explicit, read-only view of the embedded file name tree (ISO 32000-1,
//! sections 7.5, 7.7.4, 7.9.6 and 7.11). Follow the catalog and the
//! cross-reference table, never scan a page or a payload for signatures.
mod syntax;

use super::index::{Index, Span, bad, component};
use crate::archive::{ArchiveError, FormatDetail};
use std::collections::{BTreeMap, BTreeSet};
use syntax::{Cursor, Dict, Reference, Value};

const MAX_HEADER: u64 = 16 * 1024;
const MAX_TABLE: u64 = 2 << 20;
const MAX_RECORDS: u64 = 65_536;

fn unsupported(reason: &str) -> ArchiveError {
    ArchiveError::Unsupported(format!("PDF attachments: {reason}"))
}

fn field(dict: &mut Dict, name: &str) -> Result<Value, ArchiveError> {
    dict.remove(name)
        .ok_or_else(|| bad("missing PDF dictionary value"))
}

fn kind(dict: &Dict, expected: &str) -> Result<(), ArchiveError> {
    if !matches!(dict.get("Type"), Some(Value::Name(name)) if name==expected) {
        return Err(bad("incorrect PDF object type"));
    }
    Ok(())
}

struct Table(BTreeMap<Reference, Span>);

impl Table {
    fn open(index: &mut Index<'_>, file: Span) -> Result<(Self, Reference), ArchiveError> {
        let n = file.len.min(1024);
        let tail = index.read(file.part(file.len - n, n)?)?;
        let body = tail
            .trim_ascii_end()
            .strip_suffix(b"%%EOF")
            .ok_or_else(|| bad("missing PDF end marker"))?;
        let marker = b"startxref";
        let at = body
            .windows(marker.len())
            .rposition(|w| w == marker)
            .ok_or_else(|| bad("missing PDF table offset"))?;
        let mut footer = Cursor { rest: &body[at..] };
        footer.expect(marker)?;
        let start = footer.number()?;
        let end = file.len - (tail.len() - at) as u64;
        if !footer.rest.trim_ascii().is_empty() || start < 8 || start >= end {
            return Err(bad("invalid PDF table offset"));
        }
        let length = end - start;
        if length > MAX_TABLE {
            return Err(ArchiveError::LimitExceeded(
                "PDF cross-reference bytes".into(),
            ));
        }
        let data = index.read(file.part(start, length)?)?;
        let mut rows = Cursor { rest: &data };
        if !rows.take(b"xref") || rows.number()? != 0 {
            return Err(unsupported(
                "a classic cross-reference table starting at object zero is required.",
            ));
        }
        let count = rows.number()?;
        if count > MAX_RECORDS {
            return Err(ArchiveError::LimitExceeded(
                "PDF cross-reference records".into(),
            ));
        }
        if count == 0 || count > length / 16 {
            return Err(bad("short PDF cross-reference table"));
        }
        index.retain(length + count * 192)?;
        let mut positions = Vec::new();
        for id in 0..count {
            index.check()?;
            let at = rows.number()?;
            let generation = rows.number()?;
            match rows.word()? {
                b"f" => {}
                b"n" if id != 0 && generation < 65535 && (8..start).contains(&at) => {
                    positions.push((at, (id, generation)))
                }
                _ => return Err(bad("invalid PDF cross-reference record")),
            }
        }
        if rows.word()? != b"trailer" {
            return Err(unsupported("multiple cross-reference sections."));
        }
        if rows.rest.len() as u64 > MAX_HEADER {
            return Err(ArchiveError::LimitExceeded("PDF trailer".into()));
        }
        let mut trailer = rows.value(index, 0)?.dictionary()?;
        rows.skip();
        if !rows.rest.is_empty() || field(&mut trailer, "Size")?.number()? != count {
            return Err(bad("inconsistent PDF trailer"));
        }
        if ["Encrypt", "Prev", "XRefStm"]
            .iter()
            .any(|k| trailer.contains_key(*k))
        {
            return Err(unsupported("encrypted, incremental or hybrid documents."));
        }
        let root = field(&mut trailer, "Root")?.reference()?;
        // Objects may appear in any physical order. Bound each read by
        // the next in-use object or the cross-reference table itself.
        positions.sort_unstable();
        let mut objects = BTreeMap::new();
        let mut next = start;
        for (at, id) in positions.into_iter().rev() {
            if at >= next {
                return Err(bad("repeated PDF object offset"));
            }
            objects.insert(id, file.part(at, next - at)?);
            next = at;
        }
        Ok((Self(objects), root))
    }

    fn span(&self, key: Reference) -> Result<Span, ArchiveError> {
        self.0
            .get(&key)
            .copied()
            .ok_or_else(|| bad("unknown PDF object reference"))
    }

    /// Follow one reference. Anything but a stream can be stored this way.
    fn resolve(&self, index: &mut Index<'_>, value: Value) -> Result<Value, ArchiveError> {
        let Value::Reference(key) = value else {
            return Ok(value);
        };
        let span = self.span(key)?;
        if span.len > MAX_TABLE {
            return Err(ArchiveError::LimitExceeded("PDF object bytes".into()));
        }
        let bytes = index.read(span)?;
        let mut body = Cursor { rest: &bytes };
        let value = body.object(index, key)?;
        body.expect(b"endobj")?;
        body.skip();
        if !body.rest.is_empty() {
            return Err(bad("invalid PDF object boundary"));
        }
        Ok(value)
    }

    /// The payload of an unfiltered stream. Its dictionary has no recorded
    /// size, so read ahead and count only the parts around the payload as
    /// metadata.
    fn embedded_file(&self, index: &mut Index<'_>, key: Reference) -> Result<Span, ArchiveError> {
        let span = self.span(key)?;
        let bytes = index.read_ahead(span.part(0, span.len.min(MAX_HEADER))?)?;
        let mut header = Cursor { rest: &bytes };
        let mut dict = header.object(index, key)?.dictionary()?;
        kind(&dict, "EmbeddedFile")?;
        if ["F", "Filter", "DecodeParms", "FFilter", "FDecodeParms"]
            .iter()
            .any(|k| dict.contains_key(*k))
        {
            return Err(unsupported(
                "only unfiltered, local embedded streams can be exported.",
            ));
        }
        header.expect(b"stream")?;
        if !header.take(b"\r\n") && !header.take(b"\n") {
            return Err(bad("missing PDF stream line ending"));
        }
        let offset = (bytes.len() - header.rest.len()) as u64;
        index.charge_metadata(offset)?;
        let length = field(&mut dict, "Length")?;
        let len = self.resolve(index, length)?.number()?;
        if let Some(params) = dict.remove("Params")
            && let Some(size) = self.dictionary(index, params)?.remove("Size")
            && self.resolve(index, size)?.number()? != len
        {
            return Err(bad("inconsistent PDF embedded file size"));
        }
        let payload = span.part(offset, len)?;
        let rest = span.end() - payload.end();
        if rest > MAX_HEADER {
            return Err(bad("inconsistent PDF stream length"));
        }
        let suffix = if span.len == bytes.len() as u64 {
            index.charge_metadata(rest)?;
            &bytes[bytes.len() - rest as usize..]
        } else {
            &index.read(span.part(offset + len, rest)?)?
        };
        let mut ending = Cursor { rest: suffix };
        if !ending.take(b"\r\n") {
            ending.take(b"\n");
        }
        if !ending.take(b"endstream") || !ending.rest.first().is_some_and(u8::is_ascii_whitespace) {
            return Err(bad("inconsistent PDF stream length"));
        }
        ending.expect(b"endobj")?;
        ending.skip();
        if !ending.rest.is_empty() {
            return Err(bad("incorrect PDF stream boundary"));
        }
        Ok(payload)
    }

    fn dictionary(&self, index: &mut Index<'_>, value: Value) -> Result<Dict, ArchiveError> {
        self.resolve(index, value)?.dictionary()
    }
}

fn stored_file(
    index: &mut Index<'_>,
    table: &Table,
    spec: Value,
    streams: &mut BTreeSet<Reference>,
) -> Result<(), ArchiveError> {
    index.check_count(1)?;
    let mut entry = table.dictionary(index, spec)?;
    if entry.contains_key("Type") {
        kind(&entry, "Filespec")?;
    }
    if entry.contains_key("FS") || !entry.contains_key("EF") {
        return Err(unsupported("external file specifications."));
    }
    let mut embedded = table.dictionary(index, field(&mut entry, "EF")?)?;
    let key = if embedded.contains_key("UF") {
        "UF"
    } else {
        "F"
    };
    let stream = field(&mut embedded, key)?.reference()?;
    if !streams.insert(stream) {
        return Err(unsupported("multiple names for the same stream."));
    }
    let name = entry
        .remove("UF")
        .or_else(|| entry.remove("F"))
        .ok_or_else(|| bad("missing PDF attachment name"))?;
    let Value::String(raw) = table.resolve(index, name)? else {
        return Err(bad("invalid PDF attachment name"));
    };
    if raw.is_empty() {
        return Err(bad("empty PDF attachment name"));
    }
    let path = if let Some(utf16) = raw.strip_prefix(&[0xfe, 0xff]) {
        let (words, remaining) = utf16.as_chunks::<2>();
        if words.is_empty() || !remaining.is_empty() {
            return Err(bad("invalid PDF Unicode filename"));
        }
        let text = char::decode_utf16(words.iter().copied().map(u16::from_be_bytes))
            .collect::<Result<String, _>>()
            .map_err(|_| bad("invalid PDF Unicode filename"))?;
        component(text.as_bytes())
    } else {
        component(&raw)
    };
    let payload = table.embedded_file(index, stream)?;
    let details = vec![FormatDetail::new(
        "Embedded file",
        format!("{} {} R", stream.0, stream.1),
    )];
    index.raw(path, &raw, payload, details)?;
    Ok(())
}

pub(super) fn read(index: &mut Index<'_>, file: Span) -> Result<(), ArchiveError> {
    let (table, root) = Table::open(index, file)?;
    let mut catalog = table.dictionary(index, Value::Reference(root))?;
    kind(&catalog, "Catalog")?;
    let absent = || unsupported("no EmbeddedFiles name tree.");
    let mut names = table.dictionary(index, catalog.remove("Names").ok_or_else(absent)?)?;
    let mut todo = vec![names.remove("EmbeddedFiles").ok_or_else(absent)?];
    let mut visited = BTreeSet::new();
    let mut streams = BTreeSet::new();
    while let Some(node) = todo.pop() {
        index.check()?;
        if let Value::Reference(key) = &node
            && !visited.insert(*key)
        {
            return Err(bad("repeated PDF name tree node"));
        }
        let mut tree = table.dictionary(index, node)?;
        let mut list = |name| {
            tree.remove(name)
                .map(|value| table.resolve(index, value))
                .transpose()
        };
        match (list("Kids")?, list("Names")?) {
            (Some(Value::Array(kids)), None) if !kids.is_empty() => {
                for kid in kids.into_iter().rev() {
                    kid.reference()?;
                    todo.push(kid);
                }
            }
            (None, Some(Value::Array(pairs))) if pairs.len().is_multiple_of(2) => {
                index.check_count((pairs.len() / 2) as u64)?;
                let mut it = pairs.into_iter();
                while let Some(key) = it.next() {
                    if !matches!(table.resolve(index, key)?, Value::String(_)) {
                        return Err(bad("invalid PDF name tree key"));
                    }
                    let spec = it
                        .next()
                        .ok_or_else(|| bad("missing PDF file specification"))?;
                    stored_file(index, &table, spec, &mut streams)?;
                }
            }
            _ => return Err(bad("invalid PDF name tree")),
        }
    }
    if streams.is_empty() {
        return Err(absent());
    }
    index.fact("Container", "PDF embedded files");
    Ok(())
}
