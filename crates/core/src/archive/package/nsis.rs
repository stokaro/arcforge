//! NSIS installers. The files come from the instructions of the installer,
//! which are read and never run, and every block of data in it is listed:
//! one that no instruction names is shown by its place.
//!
//! An installer is a program, a first header, a header with tables, and the
//! data. All after the first header is one compressed stream, or the header
//! and each file are compressed on their own. Opening decodes everything
//! once, because only that shows the sizes, and keeps none of it.
//! `docs/installer-files.md` has the contract.

mod header;
mod paths;
mod script;
mod strings;
mod uninstaller;

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use sha2::{Digest, Sha256};

use super::super::stream::StreamFormat;
use super::super::{ArchiveError, OpenPhase, OpenProgress};
use super::input::{Layer, Part, PartInput, Window};
use super::installer::{describe_signature, trailer, u32_at};
use super::model::{Body, Contents, Item, Kind, Lead, Section};
use super::opening::{Opening, read_sized};
use header::Header;
use script::{Script, Source};

pub(super) const MAGIC: &[u8; 16] = b"\xef\xbe\xad\xdeNullsoftInst";
/// The first header: flags, the magic, the size of the header and the length
/// of all that belongs to the installer.
const FIRST_HEADER: u64 = 28;

const UNINSTALLER: u32 = 1;
const NO_CRC: u32 = 4;
const FORCE_CRC: u32 = 8;
const KNOWN_FLAGS: u32 = 15;

/// An installer of 100,000 files has a header of a few million bytes. These
/// limits also hold for work that the user starts: a small stream of zeros
/// decodes to any number of records.
const MAX_HEADER: u64 = 64 * 1024 * 1024;
const MAX_BLOCKS: usize = 1 << 20;
const COPY: usize = 64 * 1024;

const OWN: &str = "Installer data/";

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
    let mut buf = vec![0; COPY];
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

#[derive(Clone, Copy, Debug, PartialEq)]
enum Codec {
    Stored,
    Deflate,
    Bzip2,
    Lzma,
}

impl Codec {
    /// The codec of data that starts with `prefix`. LZMA has a byte of
    /// properties, a dictionary of whole mebibytes and the first byte of its
    /// coder, which is zero. No Deflate block starts like that or with the
    /// mark of a bzip2 block, whose unused bits would have to be set.
    fn of(prefix: &[u8]) -> Self {
        match prefix {
            [0x5d, 0, 0, _, _, 0, ..] => Self::Lzma,
            [0x31, ..] => Self::Bzip2,
            _ => Self::Deflate,
        }
    }

    /// `old` is for NSIS 2, whose Deflate is not that of NSIS 3.
    fn part(self, range: Window, old: bool) -> Part {
        let layer = match self {
            Self::Stored => return Part::stored(range),
            Self::Deflate if old => Layer::NsisDeflate,
            Self::Deflate => Layer::Stream(StreamFormat::DeflateRaw),
            Self::Bzip2 => Layer::NsisBzip2,
            Self::Lzma => Layer::SetupLzma,
        };
        Part::encoded(range, vec![layer])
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

/// One block of the data area.
#[derive(Clone, Copy)]
struct Block {
    /// Where its length field is. An instruction names a block by this.
    offset: u64,
    part: usize,
    start: u64,
    size: u64,
    /// It starts as an installer does, as the data of an uninstaller.
    installer: bool,
}

/// Where the blocks after the header are.
enum Rest {
    Solid {
        codec: Codec,
        part: Part,
        reader: Box<PartInput>,
    },
    Separate {
        start: u64,
        end: u64,
    },
}

struct Data<'a, 'b> {
    opening: &'a Opening<'b>,
    contents: Contents,
    blocks: Vec<Block>,
    left: u64,
    /// What is left of the memory for icon data.
    icons: u64,
    /// The Deflate is that of NSIS 2. The strings of the header tell the
    /// version, so it is not known before the header is decoded.
    old: bool,
}

impl Data<'_, '_> {
    fn charge(&mut self, bytes: u64) -> Result<(), ArchiveError> {
        self.left = self
            .left
            .checked_sub(bytes)
            .ok_or_else(|| ArchiveError::LimitExceeded("decoded NSIS bytes".into()))?;
        Ok(())
    }

    /// The header when `range` is one stream that starts with it, or `None`
    /// when it does not decode to the size of the header.
    fn solid(
        &mut self,
        codec: Codec,
        range: Window,
        size: u64,
    ) -> Result<Option<(Vec<u8>, Rest)>, ArchiveError> {
        let mut part = codec.part(range, self.old);
        part.solid = true;
        let mut reader = self.opening.open(&part)?;
        let mut length = [0; 4];
        match reader.input().read_full(&mut length) {
            Ok(4) if u64::from(u32_at(&length, 0)) == size => {}
            Ok(_) | Err(ArchiveError::InvalidArchive(_)) => return Ok(None),
            Err(error) => return Err(error),
        }
        self.charge(size + 4)?;
        let header = read_sized(reader.input(), size)?;
        let reader = Box::new(reader);
        let rest = Rest::Solid {
            codec,
            part,
            reader,
        };
        Ok(Some((header, rest)))
    }

    fn separate(
        &mut self,
        codec: Codec,
        range: Window,
        size: u64,
    ) -> Result<(Vec<u8>, Rest), ArchiveError> {
        let length = u32_at(&self.opening.read(window(range.start, 4, range.end())?)?, 0);
        let stored = window(
            range.start + 4,
            u64::from(length & 0x7fff_ffff),
            range.end(),
        )?;
        let mut part = codec.part(stored, self.old);
        let mut reader = self.opening.open(&part)?;
        self.charge(size)?;
        let header = read_sized(reader.input(), size)?;
        finish(self.opening, &mut reader)?;
        part.end = size;
        self.contents.parts.push(part);
        let rest = Rest::Separate {
            start: stored.end(),
            end: range.end(),
        };
        Ok((header, rest))
    }

    /// The header, and where the blocks after it are. The first word is the
    /// length of the header block, with a bit that says whether it is
    /// compressed. In a solid installer it is inside the stream.
    fn header(&mut self, range: Window, size: u64) -> Result<(Vec<u8>, Rest), ArchiveError> {
        let prefix = self.opening.read(window(range.start, 10, range.end())?)?;
        let word = u32_at(&prefix, 0);
        if u64::from(word) == size {
            return self.separate(Codec::Stored, range, size);
        }
        let separate = word & 0x8000_0000 != 0 && u64::from(word & 0x7fff_ffff) <= range.length - 4;
        let own = Codec::of(&prefix[4..]);
        // LZMA shows itself. The first bytes of a length can look like
        // another stream, so that one has to give the size of the header.
        if separate && own == Codec::Lzma {
            return self.separate(own, range, size);
        }
        let whole = Codec::of(&prefix);
        if let Some(found) = self.solid(whole, range, size)? {
            return Ok(found);
        }
        if whole == Codec::Lzma {
            return Err(bad("wrong solid header size"));
        }
        if separate {
            return self.separate(own, range, size);
        }
        Err(unsupported(
            "its header is compressed in a way that ArcForge does not know",
        ))
    }

    /// The header, in either form of Deflate. The two are the same up to a
    /// stored block, and in the wrong form its second length does not fit.
    fn any_header(&mut self, range: Window, size: u64) -> Result<(Vec<u8>, Rest), ArchiveError> {
        use ArchiveError::{InvalidArchive, Unsupported};
        let left = self.left;
        let error = match self.header(range, size) {
            Err(error @ (InvalidArchive(_) | Unsupported(_))) => error,
            found => return found,
        };
        self.left = left;
        self.old = true;
        match self.header(range, size) {
            Err(InvalidArchive(_) | Unsupported(_)) => Err(error),
            found => found,
        }
    }

    /// Go on in the form of Deflate that the strings of the header ask for.
    fn set_version(&mut self, old: bool, range: Window, rest: Rest) -> Result<Rest, ArchiveError> {
        if std::mem::replace(&mut self.old, old) == old {
            return Ok(rest);
        }
        match rest {
            Rest::Solid {
                codec: Codec::Deflate,
                mut reader,
                ..
            } => {
                let size = reader.input().position() - 4;
                self.left += size + 4;
                self.solid(Codec::Deflate, range, size)?
                    .map(|(_, rest)| rest)
                    .ok_or_else(|| bad("wrong solid header size"))
            }
            rest => Ok(rest),
        }
    }

    fn push(&mut self, block: Block) -> Result<(), ArchiveError> {
        if self.blocks.len() == MAX_BLOCKS {
            return Err(ArchiveError::LimitExceeded("NSIS block count".into()));
        }
        self.opening.charge(size_of::<Block>() as u64)?;
        self.blocks.push(block);
        Ok(())
    }

    /// Decode the blocks one after another. Those that start at an offset in
    /// `wanted` are kept there, as long as they are not larger than icons.
    fn walk(
        &mut self,
        rest: Rest,
        wanted: &mut BTreeMap<u64, Option<Vec<u8>>>,
    ) -> Result<(), ArchiveError> {
        let mut buffer = vec![0; COPY];
        match rest {
            Rest::Solid {
                mut part,
                mut reader,
                ..
            } => {
                let base = reader.input().position();
                loop {
                    let offset = reader.input().position() - base;
                    let mut length = [0; 4];
                    match reader.input().read_full(&mut length)? {
                        0 => break,
                        4 => {}
                        _ => return Err(bad("partial solid block length")),
                    }
                    let size = u64::from(u32_at(&length, 0));
                    self.charge(size + 4)?;
                    let start = base + offset + 4;
                    let mut found = Found::new(wanted.get_mut(&offset), self.icons);
                    let mut left = size;
                    while left > 0 {
                        let step = left.min(COPY as u64) as usize;
                        let read = reader.input().read(&mut buffer[..step])?;
                        if read == 0 {
                            return Err(bad("truncated solid block"));
                        }
                        found.take(self.opening, &buffer[..read])?;
                        self.opening.report(reader.input(), true);
                        left -= read as u64;
                    }
                    self.icons = found.left;
                    self.push(Block {
                        offset,
                        part: 0,
                        start,
                        size,
                        installer: found.installer(),
                    })?;
                }
                part.end = reader.input().position();
                finish(self.opening, &mut reader)?;
                self.contents.parts.push(part);
            }
            Rest::Separate { start: base, end } => {
                let mut at = base;
                while at < end {
                    let head = window(at, 4, end)?;
                    let tag = u32_at(&self.opening.read(head)?, 0);
                    let stored = window(head.end(), u64::from(tag & 0x7fff_ffff), end)?;
                    let codec = if tag & 0x8000_0000 == 0 {
                        Codec::Stored
                    } else {
                        let prefix = stored.length.min(6);
                        Codec::of(&self.opening.read(window(stored.start, prefix, end)?)?)
                    };
                    let mut part = codec.part(stored, self.old);
                    let mut reader = self.opening.open(&part)?;
                    let kept = wanted.get_mut(&(at - base));
                    let whole = kept.is_some() || codec != Codec::Stored;
                    let mut found = Found::new(kept, self.icons);
                    if !whole && stored.length > COPY as u64 {
                        // The head is enough. The CRC covers the rest.
                        let read = reader.input().read(&mut buffer)?;
                        found.take(self.opening, &buffer[..read])?;
                        self.charge(stored.length)?;
                    } else {
                        loop {
                            let read = reader.input().read(&mut buffer)?;
                            if read == 0 {
                                break;
                            }
                            self.charge(read as u64)?;
                            found.take(self.opening, &buffer[..read])?;
                            self.opening.report(reader.input(), true);
                        }
                        part.end = reader.input().position();
                        finish(self.opening, &mut reader)?;
                    }
                    self.icons = found.left;
                    self.push(Block {
                        offset: at - base,
                        part: self.contents.parts.len(),
                        start: 0,
                        size: part.end,
                        installer: found.installer(),
                    })?;
                    part.name = format!("Data block at byte {at}");
                    self.contents.parts.push(part);
                    at = stored.end();
                }
            }
        }
        Ok(())
    }

    fn block(&self, offset: u64) -> Option<usize> {
        self.blocks
            .binary_search_by_key(&offset, |block| block.offset)
            .ok()
    }
}

/// What one block shows while it is decoded.
struct Found<'a> {
    head: Vec<u8>,
    kept: Option<&'a mut Option<Vec<u8>>>,
    /// The bytes that can still be kept.
    left: u64,
}

impl<'a> Found<'a> {
    fn new(kept: Option<&'a mut Option<Vec<u8>>>, left: u64) -> Self {
        Self {
            head: Vec::new(),
            kept,
            left,
        }
    }

    fn take(&mut self, opening: &Opening<'_>, bytes: &[u8]) -> Result<(), ArchiveError> {
        let missing = 20 - self.head.len();
        self.head.extend(bytes.iter().take(missing));
        if let Some(kept) = &mut self.kept {
            if let Some(left) = self.left.checked_sub(bytes.len() as u64) {
                self.left = left;
                opening.charge(bytes.len() as u64)?;
                kept.get_or_insert_default().extend_from_slice(bytes);
            } else {
                **kept = None;
                self.kept = None;
            }
        }
        Ok(())
    }

    fn installer(&self) -> bool {
        self.head.get(4..) == Some(MAGIC.as_slice())
    }
}

/// Where the data of an entry is.
#[derive(Clone, Copy, Eq, Hash, Ord, PartialEq, PartialOrd)]
struct Origin {
    block: usize,
    /// The offset of the icon data, for an uninstaller that has to be built.
    icons: Option<u64>,
}

/// An entry before it has its place in the list.
struct Row {
    origin: Origin,
    /// Further instructions with the same path and the same data.
    again: u64,
    item: Item,
}

/// What the blocks and the script make together.
struct Rows<'a> {
    rows: Vec<Row>,
    used: Vec<bool>,
    known: HashMap<(Vec<u8>, Origin), usize>,
    /// The program that an uninstaller starts with, by its icon data.
    programs: BTreeMap<u64, Option<Arc<Lead>>>,
    data: &'a Data<'a, 'a>,
}

impl Rows<'_> {
    fn add(
        &mut self,
        file: script::File,
        origin: Origin,
        unicode: bool,
    ) -> Result<(), ArchiveError> {
        let Origin { block, icons } = origin;
        self.used[block] = true;
        let key = (file.path, origin);
        let opening = self.data.opening;
        opening.work((size_of::<Row>() + key.0.len()) as u64)?;
        if let Some(&row) = self.known.get(&key) {
            self.rows[row].again += 1;
            return Ok(());
        }
        opening.member()?;
        opening.charge((size_of::<Row>() + 2 * key.0.len()) as u64)?;
        let found = self.data.blocks[block];
        let mut item = Item::new(key.0.clone(), Kind::File);
        item.utf8 = unicode;
        item.path = Some(paths::shown);
        item.offset = file.at as u64;
        item.modified = file.modified;
        item.size = found.size;
        item.body = Body::Range {
            part: found.part,
            offset: found.start,
        };
        if unicode || key.0.is_ascii() {
            let path = String::from_utf8_lossy(&key.0).into_owned();
            item.facts.push(("Path in the script", path));
        }
        item.facts.push((
            "Data block",
            format!("Byte {} in the data area", found.offset),
        ));
        if file.lossy {
            item.warnings.push(
                "The name has characters that are not valid UTF-16, shown as \u{fffd}.".into(),
            );
        }
        if let Some(icons) = icons {
            if let Some(lead) = self.programs.get(&icons).cloned().flatten() {
                item.size += lead.window.length;
                item.lead = Some(lead);
                item.facts.push((
                    "Contents",
                    "The uninstaller as the installer writes it: the program of this file with the icons of the uninstaller, and the data block.".into(),
                ));
            } else {
                item.warnings.push(
                    "This is only the data of the uninstaller. ArcForge cannot build the program in front of it from this file.".into(),
                );
            }
        } else if !matches!(file.source, Source::File(_)) {
            item.facts.push((
                "Contents",
                "The uninstaller, which is stored complete.".into(),
            ));
        }
        self.known.insert(key, self.rows.len());
        self.rows.push(Row {
            origin,
            again: 0,
            item,
        });
        Ok(())
    }
}

/// The data that each file of the script has. A build of NSIS can number its
/// instructions in another way, so what they say is compared with the data.
fn resolve(
    data: &Data<'_, '_>,
    files: &[script::File],
) -> Result<Vec<Option<Origin>>, ArchiveError> {
    let mut missing = false;
    let mut found = false;
    let blocks = files
        .iter()
        .map(|file| match file.source {
            Source::File(offset) => {
                let block = data.block(offset);
                missing |= block.is_none();
                found |= block.is_some();
                block.map(|block| Origin { block, icons: None })
            }
            Source::Uninstaller(icons) => {
                let block = data.block(icons)? + 1;
                (data.blocks.get(block))
                    .is_some_and(|block| block.installer)
                    .then_some(Origin {
                        block,
                        icons: Some(icons),
                    })
            }
            Source::WholeUninstaller(offset) => {
                (data.block(offset)).map(|block| Origin { block, icons: None })
            }
        })
        .collect();
    match (missing, found) {
        (true, true) => Err(bad("file does not reference a block boundary")),
        (true, false) => Err(unsupported(
            "its instructions do not lead to its data, so it is from a build of NSIS that ArcForge does not know",
        )),
        _ => Ok(blocks),
    }
}

pub(super) fn open(opening: &Opening<'_>, start: u64) -> Result<Contents, ArchiveError> {
    let first = opening.read(window(start, FIRST_HEADER, opening.length)?)?;
    if start < 512 || first[4..20] != *MAGIC {
        return Err(bad("missing first header"));
    }
    let flags = u32_at(&first, 0);
    if flags & !KNOWN_FLAGS != 0 {
        return Err(unsupported(
            "its first header has flags that no known version sets",
        ));
    }
    let checked = flags & NO_CRC == 0 || flags & FORCE_CRC != 0;
    let crc = if checked { 4 } else { 0 };
    let size = u64::from(u32_at(&first, 20));
    let total = u64::from(u32_at(&first, 24));
    let archive_end = start
        .checked_add(total)
        .filter(|end| *end <= opening.length)
        .ok_or_else(|| {
            bad("the file ends before the end of the installer, so a part of it is missing")
        })?;
    if size < 68 || total < FIRST_HEADER + 10 + crc {
        return Err(bad("incorrect header or archive length"));
    }
    let end = archive_end - crc;
    if checked {
        verify(opening, end)?;
    }
    // The installer copies its own program into the uninstaller.
    let copied = flags & UNINSTALLER != 0;
    let behind = trailer(opening, archive_end, copied, bad)?;
    opening.member()?;
    if size > MAX_HEADER {
        return Err(ArchiveError::LimitExceeded("NSIS header bytes".into()));
    }
    opening.charge(size)?;
    opening.limits.decoder_memory.check(size)?;

    let range = window(start + FIRST_HEADER, end - start - FIRST_HEADER, end)?;
    let mut data = Data {
        opening,
        contents: Contents::default(),
        blocks: Vec::new(),
        left: opening.limits.max_read_bytes,
        icons: uninstaller::MAX_ICONS,
        old: false,
    };
    let (bytes, rest) = data.any_header(range, size)?;
    let solid = matches!(rest, Rest::Solid { .. });
    let header = Header::read(&bytes)?;
    let rest = data.set_version(header.strings.nsis_2(), range, rest)?;
    opening.check()?;
    let script = Script::read(opening, &header)?;
    let mut icons: BTreeMap<u64, Option<Vec<u8>>> = script
        .files
        .iter()
        .filter_map(|file| match file.source {
            Source::Uninstaller(offset) => Some((offset, None)),
            _ => None,
        })
        .collect();
    data.walk(rest, &mut icons)?;

    let sources = resolve(&data, &script.files)?;
    let programs = icons
        .into_iter()
        .map(|(offset, icons)| {
            let lead = icons
                .and_then(|icons| uninstaller::changes(&icons, start))
                .map(|patches| {
                    Arc::new(Lead {
                        window: Window {
                            start: 0,
                            length: start,
                        },
                        patches,
                    })
                });
            (offset, lead)
        })
        .collect();
    let mut rows = Rows {
        rows: Vec::new(),
        used: vec![false; data.blocks.len()],
        known: HashMap::new(),
        programs,
        data: &data,
    };
    let unicode = header.strings.unicode();
    let mut placed = 0_u64;
    for (file, source) in script.files.into_iter().zip(sources) {
        let Some(origin) = source else {
            continue;
        };
        if let Some(icons) = origin.icons {
            // Without a program to change, the icons are data of their own.
            let built = rows.programs.get(&icons).is_some_and(Option::is_some);
            rows.used[data.block(icons).expect("found above")] |= built;
        }
        placed += 1;
        rows.add(file, origin, unicode)?;
    }
    let Rows { mut rows, used, .. } = rows;
    let mut unnamed = 0_u64;
    for (index, block) in data.blocks.iter().enumerate() {
        if used[index] {
            continue;
        }
        opening.work(size_of::<Row>() as u64)?;
        opening.member()?;
        unnamed += 1;
        let name = format!("{OWN}Block at {}.bin", block.offset);
        let mut item = own(&name, block.offset);
        item.size = block.size;
        item.body = Body::Range {
            part: block.part,
            offset: block.start,
        };
        item.facts.push((
            "Contents",
            "A data block that no file record of the script names.".into(),
        ));
        rows.push(Row {
            origin: Origin {
                block: index,
                icons: None,
            },
            again: 0,
            item,
        });
    }
    // In the order of the data, a solid stream is decoded once for all.
    rows.sort_by_key(|row| row.origin);

    let mut table = own(&format!("{OWN}Header.bin"), range.start);
    table.size = size;
    table.body = Body::Range {
        part: 0,
        offset: if solid { 4 } else { 0 },
    };
    table.facts.push((
        "Contents",
        "Decoded NSIS header and instruction records. No original script is reconstructed.".into(),
    ));
    let mut items = Vec::with_capacity(rows.len() + 1);
    items.push(table);
    let mut following = rows
        .iter()
        .skip(1)
        .map(|row| row.origin.block)
        .collect::<Vec<_>>();
    following.push(usize::MAX);
    for (row, next) in rows.into_iter().zip(following) {
        let mut item = row.item;
        if row.again > 0 {
            let count = row.again + 1;
            let text = format!("{count} instructions write this file to the same path");
            item.facts.push(("File records", text));
        }
        let part = &data.contents.parts[data.blocks[row.origin.block].part];
        item.packed = (!solid).then_some(part.window.length);
        item.repeated = solid && next == row.origin.block;
        items.push(item);
    }

    let mut contents = data.contents;
    contents.index_digest = Some(Sha256::digest(&bytes).into());
    contents.sections.push(Section::Items(items));
    contents.fact("Format", header.strings.label());
    if flags & UNINSTALLER != 0 {
        contents.fact("Program", "An uninstaller");
    }
    contents.fact("Addresses", if header.wide { "64-bit" } else { "32-bit" });
    contents.fact(
        "Layout",
        if solid {
            "Solid stream"
        } else {
            "Independent blocks"
        },
    );
    contents.fact(
        "File paths",
        "From the file records of the script, which is not run. A file in $INSTDIR has no folder in front of its path, and other folders keep the name of their variable.",
    );
    contents.fact(
        "File records",
        format!("{placed} for {} data blocks", data.blocks.len()),
    );
    if unnamed > 0 {
        contents.fact(
            "Data without a file record",
            format!("{unnamed} blocks, listed in Installer data"),
        );
    }
    if !header.languages.is_empty() {
        let shown: Vec<_> = header
            .languages
            .iter()
            .take(64)
            .map(u16::to_string)
            .collect();
        contents.fact("Languages", shown.join(", "));
    }
    if !unicode {
        contents.code_page = Some(header.code_page());
    }
    if script.removed > 0 {
        contents.fact(
            "Unused functions",
            format!(
                "Removed by the compiler, which left {} empty instructions. If one of them wrote a file, its data is listed in Installer data without the name.",
                script.removed
            ),
        );
    }
    if script.unknown > 0 {
        contents.warnings.push(format!(
            "The script has {} instructions that ArcForge does not know. If one of them writes a file, its data is listed in Installer data without the name.",
            script.unknown
        ));
    }
    contents.fact(
        "Installer CRC32",
        if checked {
            "Correct"
        } else {
            "None. The installer was made without one."
        },
    );
    contents.checks.push(
        if checked {
            "The installer CRC32 from byte 512, every data block and all file references passed. Files have no individual checksum."
        } else {
            "The installer has no CRC32. Every data block was decoded when it was opened, and a change in the data can still go unnoticed. Files have no individual checksum."
        }
        .into(),
    );
    describe_signature(&mut contents, behind.signature);
    let mut unlisted =
        "the original setup program and its installer framing are outside the file list".to_owned();
    if behind.other > 0 {
        contents.fact(
            "Data after the installer",
            format!(
                "{} bytes that do not belong to it, not listed",
                behind.other
            ),
        );
        unlisted = format!(
            "{unlisted}, and so are {} bytes after the installer",
            behind.other
        );
    }
    contents.unlisted = Some(unlisted);
    Ok(contents)
}

/// An entry for what the installer keeps for itself.
fn own(name: &str, offset: u64) -> Item {
    let mut item = Item::new(name.as_bytes().to_vec(), Kind::File);
    item.utf8 = true;
    item.offset = offset;
    item
}
