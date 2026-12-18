//! SWF: undo the body's compression, list the tags, then save resources.
//!
//! Each tag is kept as stored. A usable image or sound is a second, generated
//! row. ActionScript is bytes, and an import is an address that nobody opens.

use crate::{Budget, Fields, Kind, Row, pdf::png, sha256};
use anyhow::{Result, anyhow, bail, ensure};
use std::io::Read;

pub struct Movie {
    pub packing: &'static str,
    pub version: u8,
    /// Everything after the eight-byte header.
    pub body: Vec<u8>,
}

/// Unpack a movie. The output stops at the declared length; a body that is
/// shorter or longer is an error here, where a player would go on.
pub fn unpack(data: &[u8], budget: &mut Budget<'_>) -> Result<Movie> {
    let (version, size) = (data.span(3, 1)?[0], data.le32(4)?);
    let size = u64::from(size)
        .checked_sub(8)
        .ok_or_else(|| anyhow!("length field"))?;
    let (packing, body) = match data.span(0, 3)? {
        b"FWS" => ("none", budget.copy(&data[8..])?),
        b"CWS" => (
            "zlib",
            budget.read(flate2::read::ZlibDecoder::new(&data[8..]).take(size + 1))?,
        ),
        b"ZWS" => {
            // Packed length, then the five LZMA property bytes.
            let (props, window) = (data.span(12, 1)?[0], data.le32(13)?);
            ensure!(window <= 64 << 20, "LZMA dictionary of {window} bytes");
            let reader =
                lzma_rust2::LzmaReader::new_with_props(&data[17..], u64::MAX, props, window, None)?;
            ("LZMA", budget.read(reader.take(size + 1))?)
        }
        _ => bail!("not a SWF file"),
    };
    ensure!(
        body.len() as u64 == size,
        "body has {} bytes, the header says {size}",
        body.len()
    );
    Ok(Movie {
        packing,
        version,
        body,
    })
}

struct Tag<'a> {
    code: u16,
    at: usize,
    data: &'a [u8],
}

fn tags<'a>(
    body: &'a [u8],
    mut at: usize,
    base: usize,
    budget: &mut Budget<'_>,
) -> Result<Vec<Tag<'a>>> {
    let mut out = Vec::new();
    while at < body.len() {
        budget.step()?;
        let start = at;
        let word = body.le16(at)?;
        let mut size = usize::from(word & 63);
        at += 2;
        if size == 63 {
            size = body.le32(at)? as usize;
            at += 4;
        }
        out.push(Tag {
            code: word >> 6,
            at: base + start,
            data: body.span(at, size)?,
        });
        at += size;
        if word >> 6 == 0 {
            break;
        }
    }
    Ok(out)
}

pub fn read(data: &[u8], budget: &mut Budget<'_>) -> Result<Vec<Row>> {
    let movie = unpack(data, budget)?;
    let side = usize::from(movie.body.span(0, 1)?[0] >> 3);
    let start = (5 + 4 * side).div_ceil(8) + 4;
    let mut rows = vec![
        Row::new(
            Kind::Unpacked,
            "file",
            "movie.swf",
            [&[b'F', b'W', b'S', movie.version], &data[4..8], &movie.body].concat(),
        )
        .note(format!("{} body, still one movie", movie.packing)),
    ];
    let mut list = tags(&movie.body, start, 8, budget)?;
    let (mut next, mut tables, mut other) = (0, None, 0_u32);
    while let Some(Tag { code, at, data }) = list.get(next).map(|t| Tag { ..*t }) {
        budget.step()?;
        next += 1;
        let source = format!("tag {code} at {at}");
        let id = || data.le16(0);
        let mut add = |kind, name: String, data: Vec<u8>, note: &str| {
            rows.push(Row::new(kind, source.clone(), name, data).note(note))
        };
        match code {
            39 => {
                // A sprite holds control tags, never another sprite.
                let inner = tags(data, 4, at + 6, budget)?;
                ensure!(
                    inner.iter().all(|t| t.code != 39),
                    "a sprite inside a sprite"
                );
                list.splice(next..next, inner);
            }
            8 => tables = Some(data),
            6 => {
                let image = data.span(2, data.len().saturating_sub(2))?;
                add(
                    Kind::Raw,
                    format!("{}.bits", id()?),
                    budget.copy(image)?,
                    "JPEG data without its tables",
                );
                let tables = tables.ok_or_else(|| anyhow!("no JPEGTables"))?;
                let head = tables.strip_suffix(b"\xFF\xD9").unwrap_or(tables);
                let tail = image.strip_prefix(b"\xFF\xD8").unwrap_or(image);
                add(
                    Kind::Generated,
                    format!("{}.jpg", id()?),
                    [head, tail].concat(),
                    "tables and data joined",
                );
            }
            21 => {
                let image = data.span(2, data.len().saturating_sub(2))?;
                add(
                    Kind::Raw,
                    format!("{}.{}", id()?, extension(image)),
                    budget.copy(image)?,
                    "image file as stored",
                );
            }
            35 => {
                let size = data.le32(2)? as usize;
                let image = data.span(6, size)?;
                add(
                    Kind::Raw,
                    format!("{}.{}", id()?, extension(image)),
                    budget.copy(image)?,
                    "image without its alpha plane",
                );
                if extension(image) == "jpg" {
                    let alpha = budget.read(flate2::read::ZlibDecoder::new(&data[6 + size..]))?;
                    add(
                        Kind::Unpacked,
                        format!("{}.alpha", id()?),
                        alpha,
                        "8-bit alpha plane",
                    );
                }
            }
            20 | 36 => {
                let (format, width, height) = (data.span(2, 1)?[0], data.le16(3)?, data.le16(5)?);
                add(
                    Kind::Raw,
                    format!("{}.lossless", id()?),
                    budget.copy(data)?,
                    "tag as stored",
                );
                if format == 5 {
                    let size = u64::from(width) * u64::from(height) * 4;
                    let pixels =
                        budget.read(flate2::read::ZlibDecoder::new(&data[7..]).take(size + 1))?;
                    ensure!(
                        pixels.len() as u64 == size,
                        "bitmap has {} of {size} bytes",
                        pixels.len()
                    );
                    let note =
                        format!("PNG of {width}x{height}, stored pixels {}", sha256(&pixels));
                    add(
                        Kind::Generated,
                        format!("{}.png", id()?),
                        bitmap(width, height, code == 36, &pixels)?,
                        &note,
                    );
                }
            }
            14 => {
                let (flags, samples) = (data.span(2, 1)?[0], data.le32(3)?);
                let sound = data.span(7, data.len().saturating_sub(7))?;
                add(
                    Kind::Raw,
                    format!("{}.sound", id()?),
                    budget.copy(sound)?,
                    &format!("format {}, {samples} samples", flags >> 4),
                );
                match flags >> 4 {
                    2 => add(
                        Kind::Generated,
                        format!("{}.mp3", id()?),
                        budget.copy(&sound[2.min(sound.len())..])?,
                        "MP3 frames without the seek field",
                    ),
                    3 => add(
                        Kind::Generated,
                        format!("{}.wav", id()?),
                        wav(flags, sound)?,
                        "WAV header added",
                    ),
                    _ => {}
                }
            }
            87 => add(
                Kind::Raw,
                format!("{}.bin", id()?),
                budget.copy(data.span(6, data.len().saturating_sub(6))?)?,
                "binary data",
            ),
            12 => add(
                Kind::Raw,
                format!("actions-{at}.bin"),
                budget.copy(data)?,
                "ActionScript bytecode, not run",
            ),
            59 => add(
                Kind::Raw,
                format!("init-{at}.bin"),
                budget.copy(&data[2.min(data.len())..])?,
                "ActionScript bytecode, not run",
            ),
            82 => {
                let name = data.text(4)?;
                add(
                    Kind::Raw,
                    format!("{name}.abc"),
                    budget.copy(&data[5 + name.len()..])?,
                    "ActionScript 3 bytecode, not run",
                );
            }
            72 => add(
                Kind::Raw,
                format!("code-{at}.abc"),
                budget.copy(data)?,
                "ActionScript 3 bytecode, not run",
            ),
            57 | 71 => add(
                Kind::Note,
                data.text(0)?,
                vec![],
                "import address, not fetched",
            ),
            77 => add(
                Kind::Raw,
                "metadata.xmp".into(),
                budget.copy(data.strip_suffix(b"\0").unwrap_or(data))?,
                "metadata",
            ),
            56 | 76 => {
                let mut place = 2;
                for _ in 0..id()? {
                    let name = data.text(place + 2)?;
                    add(
                        Kind::Note,
                        name.clone(),
                        vec![],
                        &format!("name of resource {}", data.le16(place)?),
                    );
                    place += 3 + name.len();
                }
            }
            _ => other += 1,
        }
    }
    rows.push(
        Row::new(Kind::Note, "file", "other tags", vec![])
            .note(format!("{other} tags listed without an export")),
    );
    Ok(rows)
}

fn extension(data: &[u8]) -> &'static str {
    match data {
        [0x89, b'P', b'N', b'G', ..] => "png",
        [b'G', b'I', b'F', b'8', ..] => "gif",
        _ => "jpg",
    }
}

/// XRGB or premultiplied ARGB to the straight alpha that PNG needs.
fn bitmap(width: u16, height: u16, alpha: bool, pixels: &[u8]) -> Result<Vec<u8>> {
    let straight = |v: u8, a: u8| {
        if a == 0 {
            0
        } else {
            ((u32::from(v) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8
        }
    };
    let mut out = Vec::new();
    for p in pixels.as_chunks::<4>().0 {
        match alpha {
            true => out.extend([
                straight(p[1], p[0]),
                straight(p[2], p[0]),
                straight(p[3], p[0]),
                p[0],
            ]),
            false => out.extend(&p[1..]),
        }
    }
    png(width.into(), height.into(), if alpha { 4 } else { 3 }, &out)
}

fn wav(flags: u8, sound: &[u8]) -> Result<Vec<u8>> {
    let rate = [5512_u32, 11025, 22050, 44100][usize::from(flags >> 2 & 3)];
    let (bits, channels) = (8 << (flags >> 1 & 1), u16::from(flags & 1) + 1);
    let frame = channels * bits / 8;
    let size = u32::try_from(sound.len())?;
    let mut out = [
        b"RIFF".as_slice(),
        &(size + 36).to_le_bytes(),
        b"WAVEfmt ",
        &16_u32.to_le_bytes(),
        &1_u16.to_le_bytes(),
    ]
    .concat();
    out.extend(channels.to_le_bytes());
    out.extend(rate.to_le_bytes());
    out.extend((rate * u32::from(frame)).to_le_bytes());
    out.extend(frame.to_le_bytes());
    out.extend(bits.to_le_bytes());
    out.extend(b"data");
    out.extend(size.to_le_bytes());
    out.extend(sound);
    Ok(out)
}

/// The body and the tag codes through the swf crate, for comparison.
pub fn candidate(data: &[u8]) -> Result<(String, usize)> {
    let buffer = swf::decompress_swf(data)?;
    let count = swf::parse_swf(&buffer)?.tags.len();
    Ok((sha256(&buffer.data), count))
}
