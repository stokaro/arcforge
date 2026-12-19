//! FLV: list the tags, join each track's payloads, and wrap AAC and H.264 so
//! that ordinary tools read them. Nothing is decoded.

use crate::{Budget, Fields, Kind, Row};
use anyhow::{Result, bail, ensure};

#[derive(Default)]
struct Track {
    tags: u32,
    codec: String,
    payload: Vec<u8>,
    export: Vec<u8>,
    extension: &'static str,
    config: Vec<u8>,
}

pub fn read(data: &[u8], budget: &mut Budget<'_>) -> Result<Vec<Row>> {
    ensure!(data.starts_with(b"FLV\x01"), "not FLV version 1");
    let mut at = u32::from_be_bytes(data.span(5, 4)?.try_into()?) as usize + 4;
    let (mut audio, mut video, mut rows) = (Track::default(), Track::default(), Vec::new());
    while at < data.len() {
        budget.step()?;
        let (head, size) = (data.span(at, 11)?, data.be24(at + 1)?);
        let body = data.span(at + 11, size)?;
        let end = at + 11 + size;
        let back = u32::from_be_bytes(data.span(end, 4)?.try_into()?);
        ensure!(
            back as usize == 11 + size,
            "the size after the tag at {at} is {back}"
        );
        ensure!(head[0] & 0x20 == 0, "the tag at {at} is encrypted");
        match (head[0] & 31, body) {
            (8, [first, rest @ ..]) => sound(&mut audio, *first, rest, budget)?,
            (9, [first, rest @ ..]) => picture(&mut video, *first, rest, budget)?,
            (18, _) => rows.push(
                Row::new(
                    Kind::Raw,
                    format!("tag at {at}"),
                    format!("script-{at}.amf"),
                    budget.copy(body)?,
                )
                .note("script data, not run"),
            ),
            _ => {}
        }
        at = end + 4;
    }
    for (name, track) in [("audio", audio), ("video", video)] {
        if track.tags == 0 {
            continue;
        }
        let source = format!("{name} track");
        let note = format!("{}, {} tags", track.codec, track.tags);
        rows.push(
            Row::new(
                Kind::Raw,
                source.clone(),
                format!("{name}.payload"),
                track.payload,
            )
            .note(note),
        );
        if !track.config.is_empty() {
            rows.push(
                Row::new(
                    Kind::Raw,
                    source.clone(),
                    format!("{name}.config"),
                    track.config,
                )
                .note("decoder configuration"),
            );
        }
        if !track.extension.is_empty() {
            rows.push(
                Row::new(
                    Kind::Generated,
                    source,
                    format!("{name}.{}", track.extension),
                    track.export,
                )
                .note("elementary stream, not decoded"),
            );
        }
    }
    Ok(rows)
}

fn sound(track: &mut Track, first: u8, rest: &[u8], budget: &mut Budget<'_>) -> Result<()> {
    track.tags += 1;
    let format = first >> 4;
    track.codec = format!("audio format {format}");
    budget.take(2 * rest.len() as u64)?;
    match (format, rest) {
        (10, [0, config @ ..]) => track.config = config.to_vec(),
        (10, [1, frame @ ..]) => {
            let [a, b, ..] = track.config[..] else {
                bail!("AAC data before its configuration")
            };
            let (kind, rate, channels) = (a >> 3, (a & 7) << 1 | b >> 7, b >> 3 & 15);
            ensure!(
                (1..=4).contains(&kind) && rate < 13 && channels < 8,
                "AAC configuration {a:02x}{b:02x}"
            );
            let size = frame.len() + 7;
            ensure!(size < 1 << 13, "AAC frame of {size} bytes");
            track.extension = "aac";
            track.payload.extend(frame);
            track
                .export
                .extend([0xFF, 0xF1, (kind - 1) << 6 | rate << 2 | channels >> 2]);
            track.export.extend([
                (channels & 3) << 6 | (size >> 11) as u8,
                (size >> 3) as u8,
                (size << 5) as u8 | 31,
                0xFC,
            ]);
            track.export.extend(frame);
        }
        (2 | 14, frame) => {
            track.extension = "mp3";
            track.payload.extend(frame);
            track.export.extend(frame);
        }
        (_, frame) => track.payload.extend(frame),
    }
    Ok(())
}

fn picture(track: &mut Track, first: u8, rest: &[u8], budget: &mut Budget<'_>) -> Result<()> {
    track.tags += 1;
    budget.take(2 * rest.len() as u64)?;
    if first & 0x80 != 0 {
        // The extended header names its codec by a FourCC.
        track.codec = format!(
            "video codec {}, packet type {}",
            String::from_utf8_lossy(rest.span(0, 4)?),
            first & 15
        );
        track.payload.extend(&rest[4..]);
        return Ok(());
    }
    track.codec = format!("video codec {}", first & 15);
    match (first & 15, rest) {
        (7, [0, _, _, _, config @ ..]) => {
            track.config = config.to_vec();
            let (mut at, mut count) = (6, usize::from(config.span(5, 1)?[0] & 31));
            for part in 0..2 {
                for _ in 0..count {
                    let size = usize::from(u16::from_be_bytes(config.span(at, 2)?.try_into()?));
                    track.export.extend([0, 0, 0, 1]);
                    track.export.extend(config.span(at + 2, size)?);
                    at += 2 + size;
                }
                if part == 0 {
                    count = config.span(at, 1)?[0].into();
                    at += 1;
                }
            }
        }
        (7, [1, _, _, _, units @ ..]) => {
            let width = usize::from(track.config.span(4, 1)?[0] & 3) + 1;
            let mut at = 0;
            while at < units.len() {
                let size = units
                    .span(at, width)?
                    .iter()
                    .fold(0, |n, b| n << 8 | usize::from(*b));
                track.export.extend([0, 0, 0, 1]);
                track.export.extend(units.span(at + width, size)?);
                at += width + size;
            }
            track.extension = "h264";
            track.payload.extend(units);
        }
        (_, frame) => track.payload.extend(frame),
    }
    Ok(())
}
