//! The second table: where the data of each file is, in chunks that hold one
//! file or many. Names and conditions belong to the first table.
use std::collections::BTreeMap;

use super::super::digest::{Algorithm, Check, Recorded};
use super::super::external::Files;
use super::super::input::{Layer, Part};
use super::super::model::{Body, Contents, Item};
use super::layout::Layout;
use super::protection::Lock;
use super::slices::{Payload, Place};
use super::{ArchiveError, Opening, bad, poll, u32_at, unsupported};
use crate::archive::stream::StreamFormat;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Codec {
    Stored,
    Zip,
    Bzip,
    Lzma,
    Lzma2,
}

impl Codec {
    pub(super) fn from_id(id: u8) -> Result<Self, ArchiveError> {
        match id {
            0 => Ok(Self::Stored),
            1 => Ok(Self::Zip),
            2 => Ok(Self::Bzip),
            3 => Ok(Self::Lzma),
            4 => Ok(Self::Lzma2),
            _ => Err(unsupported("unknown compression method")),
        }
    }

    const fn layer(self) -> Option<Layer> {
        match self {
            Self::Stored => None,
            Self::Zip => Some(Layer::Stream(StreamFormat::Zlib)),
            Self::Bzip => Some(Layer::Stream(StreamFormat::Bzip2)),
            Self::Lzma => Some(Layer::SetupLzma),
            Self::Lzma2 => Some(Layer::SetupLzma2),
        }
    }
}

/// The first data file of a chunk, and where it starts there.
type Key = (u32, u64);

struct Chunk {
    last: u32,
    packed: u64,
    compressed: bool,
    encrypted: bool,
    files: u32,
    end: u64,
}

struct Location {
    chunk: Key,
    offset: u64,
    size: u64,
    digest: Recorded,
    /// Seconds since 1970, in UTC or on the clock of the author.
    time: Option<i64>,
    utc: bool,
    version: Option<[u16; 4]>,
    calls: bool,
}

pub(super) struct Locations {
    chunks: BTreeMap<Key, Chunk>,
    list: Vec<Location>,
}

struct Row<'a>(&'a [u8]);

impl Row<'_> {
    fn number(&mut self) -> u32 {
        let value = u32_at(self.0, 0);
        self.0 = &self.0[4..];
        value
    }
    fn wide(&mut self) -> u64 {
        u64::from(self.number()) | u64::from(self.number()) << 32
    }
}

impl Locations {
    pub(super) fn read(
        opening: &Opening<'_>,
        layout: Layout,
        bytes: &[u8],
        count: u32,
    ) -> Result<Self, ArchiveError> {
        let width = layout.location_bytes();
        if bytes.len() as u64 != u64::from(count) * width as u64 {
            return Err(bad("incorrect location table length"));
        }
        let mut found = Self {
            chunks: BTreeMap::new(),
            list: Vec::new(),
        };
        for row in bytes.chunks_exact(width) {
            poll(opening)?;
            found.add(layout, row)?;
        }
        Ok(found)
    }

    fn add(&mut self, layout: Layout, bytes: &[u8]) -> Result<(), ArchiveError> {
        let mut row = Row(bytes);
        let (first, last) = (row.number(), row.number());
        if last < first || last > i32::MAX as u32 {
            return Err(bad("a chunk ends in a data file before its first"));
        }
        let start = if layout.wide_offsets() {
            row.wide()
        } else {
            u64::from(row.number())
        };
        let (offset, size, packed) = (row.wide(), row.wide(), row.wide());
        let end = offset
            .checked_add(size)
            .filter(|end| *end <= i64::MAX as u64)
            .ok_or_else(|| bad("invalid decoded file extent"))?;
        let (algorithm, length) = layout.digest();
        let (digest, rest) = row.0.split_at(length);
        let mut row = Row(rest);
        let ticks = row.wide();
        let (high, low) = (row.number(), row.number());
        let (width, _, bits) = layout.location_flags();
        let flags = match row.0 {
            [low, high, ..] if width == 2 => u16::from_le_bytes([*low, *high]),
            [flags, ..] => u16::from(*flags),
            [] => unreachable!("the record has room for its flags"),
        };
        let has = |bit: u16| flags & bit != 0;
        let chunk = self.chunks.entry((first, start)).or_insert(Chunk {
            last,
            packed,
            compressed: has(bits.compressed),
            encrypted: has(bits.encrypted),
            files: 0,
            end: 0,
        });
        if (chunk.last, chunk.packed) != (last, packed)
            || chunk.compressed != has(bits.compressed)
            || chunk.encrypted != has(bits.encrypted)
        {
            return Err(bad("files of one chunk describe it in different ways"));
        }
        chunk.files += 1;
        chunk.end = chunk.end.max(end);
        self.list.push(Location {
            chunk: (first, start),
            offset,
            size,
            digest: Recorded::from_bytes(algorithm, digest).expect("the length of the digest"),
            time: (ticks != 0).then(|| (ticks / 10_000_000) as i64 - 11_644_473_600),
            utc: has(bits.utc),
            version: has(bits.version).then_some([
                (high >> 16) as u16,
                high as u16,
                (low >> 16) as u16,
                low as u16,
            ]),
            calls: has(bits.calls),
        });
        Ok(())
    }

    pub(super) fn encrypted(&self) -> bool {
        self.chunks.values().any(|chunk| chunk.encrypted)
    }

    /// Find every chunk and make a part of it. The result has what each
    /// needs besides the password, for the encrypted ones.
    pub(super) fn parts(
        &self,
        opening: &Opening<'_>,
        layout: Layout,
        codec: Codec,
        payload: &mut Payload<'_>,
        contents: &mut Contents,
    ) -> Result<Vec<Option<Lock>>, ArchiveError> {
        // The old cipher has a salt in front of each chunk.
        let salted = matches!(layout.digest().0, Algorithm::Sha1);
        let mut files = Files::default();
        let mut locks = Vec::new();
        for (&(first, start), chunk) in &self.chunks {
            poll(opening)?;
            let salt = if chunk.encrypted && salted { 8 } else { 0 };
            let place = Place {
                first,
                last: chunk.last,
                start,
                packed: chunk.packed,
            };
            let found = payload.find(opening, place, 4 + salt)?;
            if found.head[..4] != *b"zlb\x1a" {
                return Err(bad("missing chunk marker"));
            }
            locks.push(chunk.encrypted.then(|| match found.head[4..].try_into() {
                Ok(salt) => Lock::Salt(salt),
                Err(_) => Lock::Place {
                    start,
                    first: first as i32,
                },
            }));
            let layer = if !chunk.compressed {
                None
            } else if codec == Codec::Stored {
                return Err(bad("compressed chunk without a codec"));
            } else {
                codec.layer()
            };
            let mut part = Part::encoded(found.window, layer.into_iter().collect());
            if part.is_stored() && chunk.packed != chunk.end {
                return Err(bad("incorrect stored size"));
            }
            part.end = chunk.end;
            part.exact_end = true;
            part.solid = chunk.files > 1;
            part.encrypted = chunk.encrypted;
            if let Some(spans) = found.spans {
                files.spans.insert(contents.parts.len(), spans);
            }
            files.members.extend(found.file.map(Ok));
            contents.parts.push(part);
        }
        if matches!(payload, Payload::Slices(_)) {
            contents.external = Some(Box::new(files));
        }
        Ok(locks)
    }

    /// Give each file its data. They come in the order of the data, so that
    /// reading them all takes one pass.
    pub(super) fn items(&self, parts: &[Part], files: Vec<(Item, u32)>) -> Vec<Item> {
        let numbers: BTreeMap<Key, usize> = self
            .chunks
            .keys()
            .enumerate()
            .map(|(number, key)| (*key, number))
            .collect();
        let mut uses = vec![0_u32; self.list.len()];
        for (_, index) in &files {
            uses[*index as usize] += 1;
        }
        let mut items: Vec<Item> = files
            .into_iter()
            .map(|(mut item, index)| {
                let location = &self.list[index as usize];
                let number = numbers[&location.chunk];
                let part = &parts[number];
                item.size = location.size;
                item.packed = (!part.solid).then(|| self.chunks[&location.chunk].packed);
                if location.utc {
                    item.modified = location.time;
                } else {
                    item.clock = location.time;
                }
                item.check = Some(Check::Digest(location.digest.clone()));
                item.body = Body::Range {
                    part: number,
                    offset: location.offset,
                };
                item.calls = location.calls;
                item.repeated = uses[index as usize] > 1;
                if let Some([a, b, c, d]) = location.version {
                    item.facts
                        .push(("File version", format!("{a}.{b}.{c}.{d}")));
                }
                item.facts
                    .push(("File location", (u64::from(index) + 1).to_string()));
                item
            })
            .collect();
        items.sort_by_key(|item| match item.body {
            Body::Range { part, offset } => (part, offset),
            _ => (usize::MAX, 0),
        });
        items
    }
}
