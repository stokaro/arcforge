//! PDF through hayro-syntax, the parser the PDF preview already builds.
//!
//! One pass over the objects of the cross-reference table finds filespecs,
//! scripts, images and metadata. It follows no reference, so a cyclic graph
//! cannot hold it. The name tree is walked only for labels, once per node.

use crate::{Budget, Kind, Row, hex, sha256};
use anyhow::{Result, anyhow, bail};
use hayro_syntax::object::{
    Array, Dict, MaybeRef, Name, ObjRef, Object, ObjectIdentifier, Stream, String as Text,
};
use hayro_syntax::{Filter, Pdf};
use md5::{Digest, Md5};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

const DEPTH: usize = 64;

#[derive(Default)]
struct Found {
    /// Stream object, then the names and places that lead to it.
    files: BTreeMap<(i32, i32), Vec<String>>,
    labels: BTreeMap<(i32, i32), String>,
    rows: Vec<Row>,
}

fn key(reference: ObjRef) -> (i32, i32) {
    (reference.obj_number, reference.gen_number)
}

/// PDFDocEncoding is close enough to Latin-1 for this study.
pub fn text(bytes: &[u8]) -> String {
    match bytes {
        [0xFE, 0xFF, rest @ ..] => {
            let units = rest
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_be_bytes([c[0], c[1]]));
            char::decode_utf16(units)
                .map(|c| c.unwrap_or('\u{FFFD}'))
                .collect()
        }
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => bytes.iter().map(|b| char::from(*b)).collect(),
    }
}

pub fn read(data: Vec<u8>, password: &str, budget: &mut Budget<'_>) -> Result<Vec<Row>> {
    let encrypted_files = attachments_encrypted(&data);
    let pdf = Pdf::new_with_password(Arc::new(data), password).map_err(|e| anyhow!("{e:?}"))?;
    if encrypted_files && password.is_empty() {
        // Without this check the parser hands out the ciphertext as the file.
        bail!("the embedded files need a password");
    }
    let mut found = Found::default();
    labels(&pdf, &mut found, budget)?;
    for object in pdf.objects() {
        budget.step()?;
        scan(&object, None, 0, &mut found, budget)?;
    }
    let files = std::mem::take(&mut found.files);
    for (id, names) in files {
        let source = format!("object {} {}", id.0, id.1);
        let Some(stream) = pdf
            .xref()
            .get::<Stream<'_>>(ObjectIdentifier::new(id.0, id.1))
        else {
            found.rows.push(
                Row::new(Kind::Note, source, names.join(", "), vec![]).note("no such stream"),
            );
            continue;
        };
        let file = unpack(&stream, budget)?;
        let label = found
            .labels
            .get(&id)
            .map(|l| format!("label {l}; "))
            .unwrap_or_default();
        let note = label + &params(&stream, &file);
        found
            .rows
            .push(Row::new(Kind::Unpacked, source, names.join(" | "), file).note(note));
    }
    let info = pdf.metadata();
    for (name, value) in [
        ("Title", &info.title),
        ("Author", &info.author),
        ("Producer", &info.producer),
    ] {
        if let Some(value) = value {
            found
                .rows
                .push(Row::new(Kind::Note, "Info", name, value.clone()).note(text(value)));
        }
    }
    Ok(found.rows)
}

/// Whether a crypt filter opens embedded files only. The parser then accepts
/// an empty password and reports the streams as clear.
fn attachments_encrypted(data: &[u8]) -> bool {
    data.windows(7).any(|w| w == b"/EFOpen")
}

/// Walk the EmbeddedFiles name tree without recursion, each node once.
fn labels(pdf: &Pdf, found: &mut Found, budget: &mut Budget<'_>) -> Result<()> {
    let Some(root) = pdf.xref().get::<Dict<'_>>(pdf.xref().root_id()) else {
        return Ok(());
    };
    let Some(tree) = root
        .get::<Dict<'_>>("Names")
        .and_then(|n| n.get::<Dict<'_>>("EmbeddedFiles"))
    else {
        return Ok(());
    };
    let (mut queue, mut seen) = (vec![tree], BTreeSet::new());
    while let Some(node) = queue.pop() {
        budget.step()?;
        if let Some(names) = node.get::<Array<'_>>("Names") {
            let mut items = names.flex_iter();
            while let (Some(label), Some(spec)) =
                (items.next::<Text<'_>>(), items.next::<Dict<'_>>())
            {
                budget.step()?;
                for id in streams(&spec) {
                    found
                        .labels
                        .entry(id)
                        .or_insert_with(|| text(label.as_bytes()));
                }
            }
        }
        for kid in node
            .get::<Array<'_>>("Kids")
            .iter()
            .flat_map(Array::raw_iter)
        {
            budget.step()?;
            if let Some(id) = kid.as_obj_ref()
                && seen.insert(key(id))
                && let Some(kid) = pdf.xref().get::<Dict<'_>>(id.into())
            {
                queue.push(kid);
            }
        }
    }
    Ok(())
}

fn streams(spec: &Dict<'_>) -> BTreeSet<(i32, i32)> {
    let files = spec.get::<Dict<'_>>("EF");
    ["UF", "F", "Unix", "Mac", "DOS"]
        .iter()
        .filter_map(|k| files.as_ref()?.get_ref(k))
        .map(key)
        .collect()
}

fn scan(
    object: &Object<'_>,
    parent: Option<ObjectIdentifier>,
    depth: usize,
    found: &mut Found,
    budget: &mut Budget<'_>,
) -> Result<()> {
    budget.step()?;
    if depth > DEPTH {
        return Ok(());
    }
    let dict = match object {
        Object::Dict(dict) => dict,
        Object::Stream(stream) => {
            return self::stream(stream, found, budget);
        }
        Object::Array(array) => {
            for item in array.raw_iter() {
                if let MaybeRef::NotRef(item) = item {
                    scan(&item, parent, depth + 1, found, budget)?;
                }
            }
            return Ok(());
        }
        _ => return Ok(()),
    };
    let id = dict.obj_id().or(parent);
    let source = id.map_or("trailer".into(), |id| {
        format!("object {} {}", id.obj_number, id.gen_number)
    });
    let word = |k: &str| dict.get::<Text<'_>>(k).map(|t| text(t.as_bytes()));
    let files = streams(dict);
    let name = word("UF").or_else(|| word("F")).unwrap_or_default();
    for file in &files {
        found.files.entry(*file).or_default().push(name.clone());
    }
    match dict
        .get::<Name<'_>>("S")
        .map(|n| n.as_str().to_owned())
        .as_deref()
    {
        Some("JavaScript") => {
            let (kind, code) = match (dict.get::<Text<'_>>("JS"), dict.get::<Stream<'_>>("JS")) {
                (Some(t), _) => (Kind::Raw, budget.copy(t.as_bytes())?),
                (_, Some(s)) => (Kind::Unpacked, unpack(&s, budget)?),
                _ => (Kind::Note, vec![]),
            };
            found
                .rows
                .push(Row::new(kind, source, "script.js", code).note("JavaScript, not run"));
        }
        Some(action @ ("URI" | "Launch" | "GoToR" | "GoToE" | "SubmitForm" | "ImportData")) => {
            let target = word("URI").or_else(|| word("F")).unwrap_or_default();
            found.rows.push(
                Row::new(Kind::Note, source, target, vec![])
                    .note(format!("{action} action, not followed")),
            );
        }
        _ if files.is_empty()
            && dict
                .get::<Name<'_>>("Type")
                .is_some_and(|t| t.as_str() == "Filespec") =>
        {
            found.rows.push(
                Row::new(Kind::Note, source, name, vec![]).note("external file, not fetched"),
            );
        }
        _ => {}
    }
    for (_, value) in dict.entries() {
        if let MaybeRef::NotRef(value) = value {
            scan(&value, id, depth + 1, found, budget)?;
        }
    }
    Ok(())
}

fn stream(stream: &Stream<'_>, found: &mut Found, budget: &mut Budget<'_>) -> Result<()> {
    let (dict, id) = (stream.dict(), stream.obj_id());
    let source = format!("object {} {}", id.obj_number, id.gen_number);
    let is = |k: &str, v: &str| dict.get::<Name<'_>>(k).is_some_and(|n| n.as_str() == v);
    if is("Type", "Metadata") {
        let data = unpack(stream, budget)?;
        found
            .rows
            .push(Row::new(Kind::Unpacked, source, "metadata.xmp", data));
        return Ok(());
    }
    if !is("Subtype", "Image") {
        return Ok(());
    }
    let filters = stream.filters();
    let raw = stream.raw_data();
    // Only a lone JPEG or JPEG 2000 filter makes the stored bytes a file.
    let last = match filters.as_slice() {
        [Filter::DctDecode] => "jpg",
        [Filter::JpxDecode] => "jp2",
        _ => "stored",
    };
    let stored = budget.copy(&raw)?;
    let chain = format!("{filters:?}");
    found
        .rows
        .push(Row::new(Kind::Raw, source.clone(), format!("image.{last}"), stored).note(chain));
    let coded = |f: &Filter| {
        matches!(
            f,
            Filter::DctDecode | Filter::JpxDecode | Filter::Jbig2Decode | Filter::CcittFaxDecode
        )
    };
    if !filters.iter().any(coded) {
        let number = |k: &str| dict.get::<u32>(k);
        let (Some(width), Some(height), Some(8)) = (
            number("Width"),
            number("Height"),
            number("BitsPerComponent"),
        ) else {
            return Ok(());
        };
        let Some(channels) = dict
            .get::<Name<'_>>("ColorSpace")
            .and_then(|n| match n.as_str() {
                "DeviceRGB" => Some(3),
                "DeviceGray" => Some(1),
                _ => None,
            })
        else {
            return Ok(());
        };
        let size = u64::from(width) * u64::from(height) * channels;
        let pixels = unpack(stream, budget)?;
        if pixels.len() as u64 != size {
            bail!("image holds {} bytes, its size needs {size}", pixels.len());
        }
        let file = png(width, height, channels as u8, &pixels)?;
        let note = format!("PNG of {width}x{height}, pixels {}", sha256(&pixels));
        found
            .rows
            .push(Row::new(Kind::Generated, source, "image.png", file).note(note));
    }
    Ok(())
}

/// Undo a stream's filters under the budget. A lone Flate without a predictor
/// is streamed here; the parser's own decoder stops at 64 MiB and returns what
/// it has as if it were whole, so any other chain that reaches it is refused.
pub fn unpack(stream: &Stream<'_>, budget: &mut Budget<'_>) -> Result<Vec<u8>> {
    let filters = stream.filters();
    let raw = stream.raw_data();
    let plain = filters
        .iter()
        .filter(|f| !matches!(f, Filter::Crypt))
        .collect::<Vec<_>>();
    let predictor = stream
        .dict()
        .get::<Dict<'_>>("DecodeParms")
        .and_then(|p| p.get::<u32>("Predictor"))
        .is_some_and(|p| p > 1);
    match plain.as_slice() {
        [] => budget.copy(&raw),
        [Filter::FlateDecode] if !predictor => budget.read(flate2::read::ZlibDecoder::new(&*raw)),
        _ => {
            let limit = usize::try_from(budget.bytes)?.min(hayro_syntax::MAX_DECODED_STREAM);
            let data = stream.decoded_within(limit).map_err(|e| anyhow!("{e:?}"))?;
            if data.len() >= limit {
                bail!("output limit reached");
            }
            budget.take(data.len() as u64)?;
            Ok(data.into_owned())
        }
    }
}

/// What /Params says about the file, checked against the bytes.
fn params(stream: &Stream<'_>, file: &[u8]) -> String {
    let Some(params) = stream.dict().get::<Dict<'_>>("Params") else {
        return "no size or checksum".into();
    };
    let size = params.get::<usize>("Size").map(|s| {
        if s == file.len() {
            "size ok"
        } else {
            "size differs"
        }
    });
    let sum = params.get::<Text<'_>>("CheckSum").map(|sum| {
        if sum.as_bytes() == Md5::digest(file).as_slice() {
            "MD5 ok".into()
        } else {
            format!("MD5 differs from {}", hex(sum.as_bytes()))
        }
    });
    format!(
        "{}, {}",
        size.unwrap_or("no size"),
        sum.unwrap_or("no checksum".into())
    )
}

/// A PNG of 8-bit gray, RGB or RGBA rows.
pub fn png(width: u32, height: u32, channels: u8, pixels: &[u8]) -> Result<Vec<u8>> {
    use std::io::Write;
    let color = match channels {
        1 => 0,
        3 => 2,
        4 => 6,
        _ => bail!("{channels} channels"),
    };
    let mut rows = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    for row in pixels.chunks_exact(usize::try_from(width)? * usize::from(channels)) {
        rows.write_all(&[0])?;
        rows.write_all(row)?;
    }
    let mut header = Vec::new();
    header.extend(width.to_be_bytes());
    header.extend(height.to_be_bytes());
    header.extend([8, color, 0, 0, 0]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    for (name, data) in [
        (b"IHDR", header),
        (b"IDAT", rows.finish()?),
        (b"IEND", vec![]),
    ] {
        out.extend(u32::try_from(data.len())?.to_be_bytes());
        out.extend(name);
        out.extend(&data);
        let mut crc = flate2::Crc::new();
        crc.update(name);
        crc.update(&data);
        out.extend(crc.sum().to_be_bytes());
    }
    Ok(out)
}

/// The same attachments through lopdf, for comparison.
pub fn lopdf_files(data: &[u8], password: &str) -> Result<BTreeMap<u32, (usize, String)>> {
    let document = match password {
        "" => lopdf::Document::load_mem(data)?,
        _ => lopdf::Document::load_mem_with_options(
            data,
            lopdf::LoadOptions::with_password(password),
        )?,
    };
    let mut out = BTreeMap::new();
    for (id, object) in &document.objects {
        let Ok(stream) = object.as_stream() else {
            continue;
        };
        if stream
            .dict
            .get(b"Type")
            .and_then(lopdf::Object::as_name)
            .is_ok_and(|n| n == b"EmbeddedFile")
        {
            let file = match stream.dict.has(b"Filter") {
                true => stream.decompressed_content_with_limit(64 << 20)?,
                false => stream.content.clone(),
            };
            out.insert(id.0, (file.len(), sha256(&file)));
        }
    }
    Ok(out)
}
