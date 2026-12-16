//! Apple Archive headers and data, as standalone archives and PKG payloads.
//! Ranges refer to the uncompressed sequence, never to an installed path.

pub(super) mod cksum;
mod header;

use super::super::ArchiveError;
use super::super::tar::input::TarInput;
use super::cpio::{finish_part, pass};
use super::input::{Frame, Layer, Part, Window};
use super::model::{Contents, Item, Section};
use super::opening::{Opening, read_sized};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub(super) fn raw(head: &[u8]) -> bool {
    head.starts_with(b"AA01") || head.starts_with(b"YAA1")
}

fn bad(reason: &str) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("Apple Archive: {reason}"))
}

pub(super) fn list(
    opening: &Opening<'_>,
    input: &mut dyn TarInput,
    part: usize,
    folder: &Arc<str>,
    decoded: bool,
    contents: &mut Contents,
) -> Result<Vec<Item>, ArchiveError> {
    let mut items = Vec::new();
    let mut index = Sha256::new();
    // A component package can have more than one Apple Archive.
    if let Some(previous) = contents.index_digest {
        index.update(previous);
    }
    index.update((part as u64).to_le_bytes());
    loop {
        opening.cancel.check()?;
        let offset = input.position();
        let mut prefix = [0; 6];
        match input.read_full(&mut prefix)? {
            0 if offset > 0 => break,
            6 if raw(&prefix) => {}
            6 if offset == 0 => {
                return Err(ArchiveError::Unsupported(
                    "The decoded payload is not an Apple Archive".into(),
                ));
            }
            6 => return Err(bad("expected another entry header")),
            _ => return Err(bad("incomplete header")),
        }
        let length = u64::from(u16::from_le_bytes([prefix[4], prefix[5]]));
        let body = length.checked_sub(6).ok_or_else(|| bad("short header"))?;
        opening.charge(length)?;
        let bytes = read_sized(input, body).map_err(|error| match error {
            ArchiveError::InvalidArchive(_) => bad("incomplete entry fields"),
            other => other,
        })?;
        index.update(prefix);
        index.update(&bytes);
        let start = input.position();
        let (item, end) = header::read(&bytes, offset, start, part)?;
        if let Some(item) = item {
            opening.member()?;
            items.push(item.inside(folder));
        }
        pass(
            input,
            end - start,
            || bad("incomplete blob"),
            &mut |input| opening.report(input, decoded),
        )?;
        opening.report(input, decoded);
    }
    contents.index_digest = Some(index.finalize().into());
    Ok(items)
}

pub(super) fn describe(contents: &mut Contents, items: &[Item], part: &Part) {
    if items.iter().any(|i| i.check.is_some()) {
        contents.checks.push(
            "Each file is compared with all the checksums in its Apple Archive header.".into(),
        );
    } else if !part.covered {
        contents
            .checks
            .push("This Apple Archive records no checksums for its files.".into());
    }
}

pub(super) fn open(opening: &Opening<'_>) -> Result<Contents, ArchiveError> {
    let frame = Frame::of(&opening.head);
    let mut part = Part::encoded(
        Window {
            start: 0,
            length: opening.length,
        },
        frame.map(Layer::Apple).into_iter().collect(),
    );
    let mut input = opening.open(&part)?;
    let mut contents = Contents::default();
    let mut items = list(
        opening,
        input.input(),
        0,
        &"".into(),
        frame.is_some(),
        &mut contents,
    )?;
    part.end = input.input().position();
    part.solid = !part.is_stored();
    finish_part(
        opening,
        &mut contents,
        &mut part,
        &mut input,
        "Apple Archive",
        false,
    )?;
    for item in &mut items {
        item.attested = part.covered;
    }
    contents.fact(
        "Compression",
        frame.map_or("None", |f| part.label(Layer::Apple(f))),
    );
    describe(&mut contents, &items, &part);
    contents.parts.push(part);
    contents.sections.push(Section::Items(items));
    Ok(contents)
}
