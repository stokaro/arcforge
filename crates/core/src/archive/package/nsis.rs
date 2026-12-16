//! Static NSIS 3 Unicode file records. Validate the entire physical
//! envelope, instruction block and data framing before exposing any file.
//! Discard decoded data as we count it. Export reopens a bounded part.
mod records;

use std::collections::BTreeMap;

use super::super::stream::StreamFormat;
use super::super::{ArchiveError, OpenPhase, OpenProgress};
use super::input::{Layer, Part, PartInput, Window};
use super::installer::u32_at;
use super::model::{Body, Contents, Item, Kind, Section};
use super::opening::{Opening, read_sized};

pub(super) const MAGIC: &[u8; 16] = b"\xef\xbe\xad\xdeNullsoftInst";

fn bad(reason: &str) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("Invalid NSIS installer: {reason}"))
}
fn unsupported(reason: &str) -> ArchiveError {
    ArchiveError::Unsupported(format!("NSIS installer: {reason}"))
}

fn window(start: u64, len: u64, end: u64) -> Result<Window, ArchiveError> {
    Window::new(start, len, end).ok_or_else(|| bad("block outside its data area"))
}

fn verify(opening: &Opening<'_>, end: u64) -> Result<(), ArchiveError> {
    let mut hash = crc32fast::Hasher::new();
    let mut part = opening.open(&Part::stored(window(512, end - 512, end)?))?;
    let mut buf = vec![0; 64 * 1024];
    loop {
        let n = part.input().read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        opening.progress.report(OpenProgress::bytes(
            OpenPhase::Reading,
            part.input().position(),
            Some(end - 512),
        ));
    }
    let crc = opening.read(window(end, 4, opening.length)?)?;
    if hash.finalize() != u32_at(&crc, 0) {
        return Err(bad("CRC32 mismatch"));
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
enum Codec {
    Stored,
    Deflate,
    Lzma,
}

impl Codec {
    fn of(prefix: &[u8]) -> Result<Self, ArchiveError> {
        match prefix {
            [0x31, ..] => Err(unsupported("NSIS bzip2 data")),
            [0x5d, 0, ..] => Ok(Self::Lzma),
            [] => Err(bad("empty compressed block")),
            _ => Ok(Self::Deflate),
        }
    }

    fn part(self, range: Window) -> Part {
        match self {
            Self::Stored => Part::stored(range),
            Self::Deflate => Part::encoded(range, vec![Layer::Stream(StreamFormat::DeflateRaw)]),
            Self::Lzma => Part::encoded(range, vec![Layer::SetupLzma]),
        }
    }
}

fn finish(opening: &Opening<'_>, input: &mut PartInput) -> Result<(), ArchiveError> {
    if input.input().read(&mut [0])? != 0 {
        return Err(bad("unexpected trailing data"));
    }
    if let PartInput::Decoded(reader) = input {
        reader.finish(&opening.file)?.decoded?;
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct Location {
    part: usize,
    offset: u64,
    size: u64,
}

impl Location {
    fn apply(self, item: &mut Item) {
        item.size = self.size;
        item.body = Body::Range {
            part: self.part,
            offset: self.offset,
        };
    }
}

struct Data<'a, 'b> {
    opening: &'a Opening<'b>,
    contents: Contents,
    // These are offsets of genuine length fields, never unchecked
    // addresses supplied by a File instruction.
    blocks: BTreeMap<u64, Location>,
    left: u64,
}

impl Data<'_, '_> {
    fn charge(&mut self, bytes: u64) -> Result<(), ArchiveError> {
        self.left = self
            .left
            .checked_sub(bytes)
            .ok_or_else(|| ArchiveError::LimitExceeded("decoded NSIS bytes".into()))?;
        Ok(())
    }

    fn block(&mut self, offset: u64, location: Location) -> Result<(), ArchiveError> {
        if self.blocks.len() as u64 >= self.opening.members_left() {
            return Err(ArchiveError::LimitExceeded("NSIS block count".into()));
        }
        self.opening.charge(size_of::<(u64, Location)>() as u64)?;
        self.blocks.insert(offset, location);
        Ok(())
    }

    fn solid(
        &mut self,
        codec: Codec,
        range: Window,
        size: u64,
    ) -> Result<(Vec<u8>, Location), ArchiveError> {
        let mut part = codec.part(range);
        part.solid = true;
        let mut reader = self.opening.open(&part)?;
        let input = reader.input();
        let mut length = [0; 4];
        if input.read_full(&mut length)? != 4 || u64::from(u32_at(&length, 0)) != size {
            return Err(bad("wrong solid header size"));
        }
        self.charge(size + 4)?;
        let header = read_sized(input, size)?;
        let base = input.position();
        loop {
            let at = input.position();
            match input.read_full(&mut length)? {
                0 => break,
                4 => {}
                _ => return Err(bad("partial solid block length")),
            }
            let size = u64::from(u32_at(&length, 0));
            self.charge(size + 4)?;
            self.block(
                at - base,
                Location {
                    part: 0,
                    offset: at + 4,
                    size,
                },
            )?;
            let mut remaining = size;
            while remaining != 0 {
                let step = remaining.min(64 * 1024);
                if input.skip(step)? != step {
                    return Err(bad("truncated solid block"));
                }
                self.opening.report(input, true);
                remaining -= step;
            }
        }
        part.end = input.position();
        finish(self.opening, &mut reader)?;
        self.contents.parts.push(part);
        Ok((
            header,
            Location {
                part: 0,
                offset: 4,
                size,
            },
        ))
    }

    fn independent(
        &mut self,
        codec: Codec,
        range: Window,
        first: u32,
        size: u64,
    ) -> Result<(Vec<u8>, Location), ArchiveError> {
        let initial = window(range.start + 4, u64::from(first & 0x7fff_ffff), range.end())?;
        let mut part = codec.part(initial);
        let mut reader = self.opening.open(&part)?;
        self.charge(size)?;
        let header = read_sized(reader.input(), size)?;
        finish(self.opening, &mut reader)?;
        part.end = size;
        self.contents.parts.push(part);
        let base = initial.end();
        let mut pos = base;
        let mut buffer = vec![0; 64 * 1024];
        while pos < range.end() {
            let tag = u32_at(&self.opening.read(window(pos, 4, range.end())?)?, 0);
            let block = window(pos + 4, u64::from(tag & 0x7fff_ffff), range.end())?;
            let mut part = if tag & 0x8000_0000 == 0 {
                self.charge(block.length)?;
                Part::stored(block)
            } else {
                if codec == Codec::Stored {
                    return Err(unsupported(
                        "compressed file with no compressor in the header",
                    ));
                }
                let mut part = codec.part(block);
                let mut reader = self.opening.open(&part)?;
                let input = reader.input();
                loop {
                    let n = input.read(&mut buffer)?;
                    if n == 0 {
                        break;
                    }
                    self.charge(n as u64)?;
                    self.opening.report(input, true);
                }
                part.end = input.position();
                finish(self.opening, &mut reader)?;
                part
            };
            let index = self.contents.parts.len();
            self.block(
                pos - base,
                Location {
                    part: index,
                    offset: 0,
                    size: part.end,
                },
            )?;
            part.name = format!("Data block at byte {pos}");
            self.contents.parts.push(part);
            pos = block.end();
        }
        Ok((
            header,
            Location {
                part: 0,
                offset: 0,
                size,
            },
        ))
    }
}

pub(super) fn open(opening: &Opening<'_>, start: u64) -> Result<Contents, ArchiveError> {
    let first = opening.read(window(start, 28, opening.length)?)?;
    if start < 512 || first[4..20] != *MAGIC {
        return Err(bad("missing first header"));
    }
    let flags = u32_at(&first, 0);
    if flags & !0x0a != 0 {
        return Err(unsupported("custom layout, uninstaller or no CRC"));
    }
    let size = u64::from(u32_at(&first, 20));
    let total = u64::from(u32_at(&first, 24));
    let archive_end = start
        .checked_add(total)
        .filter(|v| *v <= opening.length)
        .ok_or_else(|| bad("incorrect archive length"))?;
    if size < 68 || total < 40 {
        return Err(bad("incorrect header or archive length"));
    }
    let end = archive_end - 4;
    verify(opening, end)?;
    if archive_end != opening.length {
        if super::installer::certificate_trailer(opening, archive_end)? {
            return Err(unsupported("a trailing PE certificate table"));
        }
        return Err(bad("unexpected trailing data"));
    }
    opening.member()?;
    opening.charge(size)?;
    opening.limits.decoder_memory.check(size)?;
    let range = window(start + 28, total - 32, end)?;
    let prefix = opening.read(window(range.start, 8, end)?)?;
    let word = u32_at(&prefix, 0);
    // In a non-solid package the length word precedes the header.
    // In a solid package even this word is inside the compressed stream.
    // An 8 MiB dictionary begins with 5D 00 00 80, indistinguishable
    // from a compressed length of 93 until the range coder's first byte.
    let solid_lzma = prefix.starts_with(&[0x5d, 0, 0]) && prefix[5] == 0;
    let separate = word as u64 == size
        || !solid_lzma
            && word & 0x8000_0000 != 0
            && u64::from(word & 0x7fff_ffff) <= range.length - 4;
    let codec = if word as u64 == size {
        Codec::Stored
    } else if separate {
        Codec::of(&prefix[4..])?
    } else {
        Codec::of(&prefix)?
    };
    let mut data = Data {
        opening,
        contents: Contents::default(),
        blocks: BTreeMap::new(),
        left: opening.limits.max_read_bytes,
    };
    let (header, location) = if separate {
        data.independent(codec, range, word, size)?
    } else {
        data.solid(codec, range, size)?
    };
    let mut items = Vec::new();
    let mut metadata = Item::new(b"Installer data/Header.bin".to_vec(), Kind::File);
    metadata.utf8 = true;
    metadata.offset = range.start;
    location.apply(&mut metadata);
    metadata.facts.push((
        "Contents",
        "Decoded NSIS header and instruction records. No original script is reconstructed.".into(),
    ));
    items.push(metadata);
    let mut used = std::collections::BTreeSet::new();
    for file in records::files(opening, &header)? {
        let mut item = file.item;
        let block = data
            .blocks
            .get(&file.block)
            .ok_or_else(|| bad("file does not reference a block boundary"))?;
        block.apply(&mut item);
        used.insert(file.block);
        items.push(item);
    }
    if used.len() != data.blocks.len() {
        return Err(unsupported("unreferenced data blocks"));
    }
    let mut contents = data.contents;
    contents.sections.push(Section::Items(items));
    contents.fact("Format", "NSIS 3 Unicode");
    contents.fact(
        "Layout",
        if separate {
            "Independent blocks"
        } else {
            "Solid stream"
        },
    );
    contents.fact(
        "File paths",
        "Reconstructed from literal file records under $INSTDIR",
    );
    contents.checks.push("The installer CRC32 from byte 512, every data block and all file references passed. Files have no individual checksum.".into());
    contents.unlisted = Some(
        "the original setup program and its installer framing are outside the file list".into(),
    );
    Ok(contents)
}
