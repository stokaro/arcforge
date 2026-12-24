//! The bundles of games made with Unity: UnityFS, the older UnityRaw and
//! UnityWeb, and the UnityWebData that a build for the web puts around one.
//! The files are parts of one row of data, which is packed in blocks, so a
//! file has no packed data of its own. The layout follows UnityPy 1.25.4
//! (MIT), read as a description, and Unity's own test files.

use std::collections::BTreeSet;
use std::io::{BufReader, Read};
use std::ops::Range;
use std::sync::Arc;

use lzma_rust2::LzmaReader;

use super::{
    Archive, BudgetReader, CHUNK, Checked, Fields, Kind, List, MAX_NAME, Member, Opening, STORED,
    Sums, UNITY, Work, damaged, invalid, unsupported,
};
use crate::archive::container;
use crate::archive::members::fields::Subject;
use crate::archive::members::forward::Forward;
use crate::archive::registry::OpenedArchive;
use crate::archive::source::SourceWindow;
use crate::archive::stream::{lzma_lc_lp, lzma_memory};
use crate::archive::{ArchiveError, FormatDetail, NameResolution};

const NAME: &str = "Unity bundle";
const SUBJECT: Subject = Subject {
    name: "Unity",
    kind: "bundle",
};
pub(super) const LZ4: &str = "lz4";
pub(super) const LZMA: &str = "lzma";

const FS: &[u8] = b"UnityFS\0";
const RAW: &[u8] = b"UnityRaw\0";
const WEB: &[u8] = b"UnityWeb\0";
const WEB_DATA: &[u8] = b"UnityWebData1.0\0";

/// The part of a file that has the header of a bundle.
const HEAD: u64 = 1024;
/// The longest version of the engine that is read.
const MAX_VERSION: usize = 256;

/// The flags of a UnityFS bundle.
const CODEC: u32 = 0x3F;
const LIST_AT_END: u32 = 0x80;
const ALIGNED_DATA: u32 = 0x200;
const ENCRYPTED: u32 = 0x1400;
/// The flag of an encrypted block.
const BLOCK_ENCRYPTED: u16 = 0x100;

/// The method, the properties and the size of the dictionary of LZMA.
const LZMA_HEAD: u64 = 5;
/// The older bundles have the size of the data after them.
const OLD_LZMA_HEAD: u64 = 13;
/// LZ4 cannot make its data shorter than this part of it.
const MOST_LZ4: u64 = 255;

pub(super) fn recognizes(prefix: &[u8]) -> bool {
    [FS, RAW, WEB, WEB_DATA]
        .iter()
        .any(|signature| prefix.starts_with(signature))
}

/// How a block is packed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Codec {
    Stored,
    Lz4,
    Lzma {
        /// The bytes before the data.
        head: u64,
        properties: u8,
        window: u32,
    },
    /// Not read: the number of its method.
    Other(u16),
    Encrypted,
}

impl Codec {
    fn of(flags: u16) -> Self {
        match flags & CODEC as u16 {
            _ if flags & BLOCK_ENCRYPTED != 0 => Self::Encrypted,
            0 => Self::Stored,
            // The properties are in the data, and `lzma` reads them.
            1 => Self::Lzma {
                head: LZMA_HEAD,
                properties: 0,
                window: 0,
            },
            2 | 3 => Self::Lz4,
            other => Self::Other(other),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Stored => STORED,
            Self::Lz4 => LZ4,
            Self::Lzma { .. } => LZMA,
            Self::Other(4) => "lzham",
            Self::Other(5) => "zstd",
            Self::Other(_) => "unknown",
            Self::Encrypted => "encrypted",
        }
    }

    fn refusal(self) -> Option<String> {
        let method = match self {
            Self::Stored | Self::Lz4 | Self::Lzma { .. } => return None,
            Self::Encrypted => {
                return Some("The file has the encryption of Unity China. The key is not in the bundle, and ArcForge cannot take the key of a game yet.".into());
            }
            Self::Other(4) => "LZHAM compression".into(),
            Self::Other(5) => "Zstandard compression".into(),
            Self::Other(method) => format!("the unknown compression method {method}"),
        };
        Some(format!(
            "The file has {method}. ArcForge does not read this in Unity bundles."
        ))
    }
}

/// A part of the data that is packed on its own.
#[derive(Clone, Copy, Debug)]
struct Block {
    /// Where it is in the source.
    at: u64,
    stored: u64,
    /// Where it starts in the unpacked data.
    from: u64,
    size: u64,
    codec: Codec,
}

impl Block {
    fn end(&self) -> u64 {
        self.from + self.size
    }

    fn check(&self, reader: &BudgetReader) -> Result<(), ArchiveError> {
        match self.at.checked_add(self.stored) {
            Some(end) if end <= reader.len() => Ok(()),
            _ => Err(invalid(NAME, "a block of the data lies outside the file")),
        }
    }

    /// Whether LZ4 can have packed the data to this size.
    fn is_possible_lz4(&self) -> bool {
        self.size <= self.stored.saturating_mul(MOST_LZ4)
    }

    /// The memory to unpack it. A block that is refused first takes none, so
    /// that it does not stop the files in the others.
    fn memory(&self) -> u64 {
        match self.codec {
            Codec::Lz4 if !self.is_possible_lz4() => 0,
            Codec::Lz4 => self.stored.saturating_add(self.size),
            Codec::Lzma {
                properties, window, ..
            } => lzma_memory(window.into(), lzma_lc_lp(properties)) + CHUNK as u64,
            Codec::Stored | Codec::Other(_) | Codec::Encrypted => 0,
        }
    }

    /// Read the properties of LZMA, which say how much memory it takes.
    fn lzma(&mut self, reader: &mut BudgetReader) -> Result<(), ArchiveError> {
        let Codec::Lzma {
            head,
            properties,
            window,
        } = &mut self.codec
        else {
            return Ok(());
        };
        if self.stored < *head || self.at.saturating_add(*head) > reader.len() {
            // Reported when a file in the block is read.
            return Ok(());
        }
        let mut bytes = [0; LZMA_HEAD as usize];
        reader.read_at(self.at, &mut bytes)?;
        let [first, dictionary @ ..] = bytes;
        *properties = first;
        // A distance cannot pass the start of the data.
        let most = u32::try_from(self.size).unwrap_or(u32::MAX);
        *window = u32::from_le_bytes(dictionary).min(most).max(4096);
        Ok(())
    }

    /// Unpack a block with LZ4 into `data`.
    fn lz4(&self, reader: &mut BudgetReader, data: &mut Vec<u8>) -> Result<(), ArchiveError> {
        self.check(reader)?;
        let damaged = || invalid(NAME, "a block with LZ4 is damaged");
        if !self.is_possible_lz4() {
            return Err(damaged());
        }
        let memory = |_| ArchiveError::LimitExceeded("decoder memory".into());
        let (stored, size) = (self.stored as usize, self.size as usize);
        let mut packed = Vec::new();
        packed.try_reserve_exact(stored).map_err(memory)?;
        packed.resize(stored, 0);
        for (index, part) in packed.chunks_mut(CHUNK).enumerate() {
            reader.check()?;
            reader.read_at(self.at + (index * CHUNK) as u64, part)?;
        }
        data.clear();
        data.try_reserve_exact(size).map_err(memory)?;
        data.resize(size, 0);
        match lz4_flex::block::decompress_into(&packed, data) {
            Ok(count) if count == size => Ok(()),
            _ => Err(damaged()),
        }
    }

    /// All of the unpacked data, which is known to be small.
    fn whole(&self, reader: &mut BudgetReader) -> Result<Vec<u8>, ArchiveError> {
        self.check(reader)?;
        if let Some(reason) = self.codec.refusal() {
            return Err(unsupported(
                NAME,
                format_args!("the list of the files cannot be read. {reason}"),
            ));
        }
        let mut data = Vec::new();
        if self.codec == Codec::Lz4 {
            self.lz4(reader, &mut data)?;
        } else {
            let mut stream = Stream::new(0, self, reader)?;
            (&mut stream)
                .take(self.size)
                .read_to_end(&mut data)
                .map_err(|error| damaged(NAME, error))?;
            reader.account_archive_reads(stream.input.taken())?;
        }
        Ok(data)
    }
}

/// The input of a block that is read forward.
enum Input {
    Stored(BufReader<Forward>),
    Lzma(Box<LzmaReader<BufReader<Forward>>>),
}

impl Input {
    /// The bytes of the source that were read since the last call.
    fn taken(&mut self) -> u64 {
        match self {
            Self::Stored(input) => input.get_mut().taken(),
            Self::Lzma(decoder) => decoder.inner_mut().get_mut().taken(),
        }
    }
}

/// A block that is unpacked forward, and how far it was.
struct Stream {
    block: usize,
    at: u64,
    input: Input,
}

impl Stream {
    fn new(index: usize, block: &Block, reader: &BudgetReader) -> Result<Self, ArchiveError> {
        // The first files of a block that is cut short can be read.
        let end = block.at.saturating_add(block.stored).min(reader.len());
        let source = reader
            .source()
            .map(Arc::clone)
            .ok_or_else(|| unsupported(NAME, "the bundle is not read from a source"))?;
        let input = |head: u64| {
            let at = block.at.saturating_add(head).min(end);
            BufReader::with_capacity(CHUNK, Forward::new(source, at, end))
        };
        let input = match block.codec {
            Codec::Lzma {
                head,
                properties,
                window,
            } => {
                if block.stored < head {
                    return Err(invalid(NAME, "a block with LZMA is cut short"));
                }
                let decoder =
                    LzmaReader::new_with_props(input(head), block.size, properties, window, None)
                        .map_err(|error| damaged(NAME, error))?;
                Input::Lzma(Box::new(decoder))
            }
            _ => Input::Stored(input(0)),
        };
        Ok(Self {
            block: index,
            at: 0,
            input,
        })
    }
}

impl Read for Stream {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = match &mut self.input {
            Input::Stored(input) => input.read(buffer),
            Input::Lzma(decoder) => decoder.read(buffer),
        }?;
        self.at += count as u64;
        Ok(count)
    }
}

/// What is kept from one file to the next. Files that follow one another are
/// often in the same block.
#[derive(Default)]
pub(super) struct State {
    /// The last block with LZ4.
    unpacked: Option<(usize, Vec<u8>)>,
    /// The block with LZMA that is being unpacked.
    stream: Option<Stream>,
}

#[derive(Debug, Default)]
struct Unity {
    /// The signature and the version of the bundle.
    bundle: String,
    engine: String,
    blocks: Vec<Block>,
    /// The blocks that are packed, and those that are not read, in order. A
    /// hostile bundle has many files over the same blocks, so what is in the
    /// blocks of a file must be found without a look at each of them.
    packed: Vec<usize>,
    unread: Vec<usize>,
    /// The most memory that a block takes.
    memory: u64,
    /// Whether the blocks follow each other without space between them.
    joined: bool,
    /// Bytes after the bundle.
    after: u64,
}

impl Unity {
    fn push(&mut self, block: Block) {
        let index = self.blocks.len();
        if block.codec != Codec::Stored {
            self.packed.push(index);
        }
        if block.codec.refusal().is_some() {
            self.unread.push(index);
        }
        self.memory = self.memory.max(block.memory());
        self.blocks.push(block);
    }

    /// Compare the `length` that the header has with the `end` of the file. A
    /// length that ends before the data at `start` says nothing.
    fn compare(&mut self, length: u64, start: u64, end: u64) -> Vec<String> {
        if length <= end {
            self.after = if length < start { 0 } else { end - length };
            return Vec::new();
        }
        vec![format!(
            "The bundle says that it has {length} bytes, but only {end} are here. Files at its end cannot be read."
        )]
    }

    /// The blocks that have the `size` bytes at `at` of the unpacked data.
    fn blocks_of(&self, at: Option<u64>, size: u64) -> Range<usize> {
        let Some(at) = at.filter(|_| size > 0) else {
            return 0..0;
        };
        let first = self.blocks.partition_point(|block| block.end() <= at);
        let end = at.saturating_add(size);
        first..self.blocks.partition_point(|block| block.from < end)
    }

    /// The first block of `sorted` that is in `range`.
    fn first(&self, sorted: &[usize], range: &Range<usize>) -> Option<&Block> {
        let index = sorted.get(sorted.partition_point(|&index| index < range.start))?;
        self.blocks.get(*index).filter(|_| *index < range.end)
    }

    /// How the data of a file is packed. If its blocks differ, a method that
    /// is not read goes first, and stored data last.
    fn codec(&self, at: Option<u64>, size: u64) -> Codec {
        let range = self.blocks_of(at, size);
        self.first(&self.unread, &range)
            .or_else(|| self.first(&self.packed, &range))
            .map_or(Codec::Stored, |block| block.codec)
    }

    /// Give the bytes `from..to` of a block with LZMA to `output`.
    fn forward(
        &self,
        index: usize,
        (from, to): (u64, u64),
        state: &mut State,
        reader: &mut BudgetReader,
        output: &mut Checked<'_>,
    ) -> Result<(), ArchiveError> {
        // Go on from the file before, or start again.
        let mut stream = match state.stream.take() {
            Some(stream) if stream.block == index && stream.at <= from => stream,
            _ => Stream::new(index, &self.blocks[index], reader)?,
        };
        let mut chunk = vec![0; CHUNK];
        while stream.at < to {
            reader.check()?;
            let pass = stream.at < from;
            let left = if pass { from } else { to } - stream.at;
            let part = &mut chunk[..left.min(CHUNK as u64) as usize];
            let count = stream.read(part).map_err(|error| damaged(NAME, error))?;
            reader.account_archive_reads(stream.input.taken())?;
            if count == 0 {
                return Err(invalid(NAME, "a block is shorter than its recorded size"));
            }
            if pass {
                output.pass(count as u64)?;
            } else {
                output.take(&part[..count])?;
            }
        }
        state.stream = Some(stream);
        Ok(())
    }
}

impl Kind for Unity {
    const NAME: &'static str = NAME;
    const FORMAT: &'static str = UNITY;
    const CHECKSUMS: bool = false;
    /// Where the file starts in the unpacked data, if it lies in it.
    type Body = Option<u64>;
    type State = State;

    fn utf8(&self, member: &Member<Self::Body>) -> bool {
        std::str::from_utf8(&member.name).is_ok()
    }

    fn work(&self, member: &Member<Self::Body>) -> Work {
        let range = self.blocks_of(member.body, member.size);
        // LZMA has to be unpacked from the start of the block.
        let before = match (self.blocks.get(range.start), member.body) {
            (Some(block), Some(at)) if matches!(block.codec, Codec::Lzma { .. }) => at - block.from,
            _ => 0,
        };
        Work {
            memory: if range.is_empty() { 0 } else { self.memory },
            before,
        }
    }

    fn separate(&self, member: &Member<Self::Body>) -> bool {
        self.codec(member.body, member.size) == Codec::Stored
    }

    fn decode(
        &self,
        member: &Member<Self::Body>,
        state: &mut State,
        reader: &mut BudgetReader,
        output: &mut Checked<'_>,
    ) -> Result<(), ArchiveError> {
        let start = member
            .body
            .ok_or_else(|| invalid(NAME, "the data of a file lies outside it"))?;
        let end = start + member.size;
        for index in self.blocks_of(member.body, member.size) {
            let block = &self.blocks[index];
            let from = start.max(block.from) - block.from;
            let to = end.min(block.end()) - block.from;
            if from >= to {
                continue;
            }
            match block.codec {
                Codec::Stored => {
                    output.copy(reader, block.at + from, to - from, &mut |_| {})?;
                }
                Codec::Lz4 => {
                    let data = match state.unpacked.take() {
                        Some((last, data)) if last == index => data,
                        last => {
                            // Only one block is in memory.
                            state.stream = None;
                            let mut data = last.map(|(_, data)| data).unwrap_or_default();
                            block.lz4(reader, &mut data)?;
                            data
                        }
                    };
                    output.take(&data[from as usize..to as usize])?;
                    state.unpacked = Some((index, data));
                }
                Codec::Lzma { .. } => {
                    state.unpacked = None;
                    self.forward(index, (from, to), state, reader, output)?;
                }
                Codec::Other(_) | Codec::Encrypted => {
                    return Err(ArchiveError::Unsupported(
                        block.codec.refusal().unwrap_or_default(),
                    ));
                }
            }
        }
        Ok(())
    }

    fn path(&self, _member: &Member<Self::Body>, _name: &mut NameResolution) {}

    fn window(&self, member: &Member<Self::Body>) -> Option<SourceWindow> {
        let range = self.blocks_of(member.body, member.size);
        let block = self.blocks.get(range.start)?;
        if !self.separate(member) || !(self.joined || range.len() == 1) {
            return None;
        }
        SourceWindow::new(block.at + (member.body? - block.from), member.size).ok()
    }

    fn details(&self, member: Option<&Member<Self::Body>>) -> Vec<FormatDetail> {
        if member.is_some() {
            return Vec::new();
        }
        let mut details = vec![FormatDetail::new("Bundle", self.bundle.clone())];
        // Unity writes zeros if the version is left out of the bundle.
        if !["", "0.0.0"].contains(&self.engine.as_str()) {
            details.push(FormatDetail::new("Unity version", self.engine.clone()));
        }
        let codecs: BTreeSet<_> = self
            .blocks
            .iter()
            .map(|block| container::codec_label(block.codec.name()))
            .collect();
        details.push(FormatDetail::new(
            "Compression",
            codecs.into_iter().collect::<Vec<_>>().join(", "),
        ));
        details
    }

    fn checks(&self) -> Vec<String> {
        vec!["The format has no checksum for the files, so only their lengths are compared.".into()]
    }

    fn unlisted(&self) -> Option<String> {
        (self.after > 0).then(|| format!("{} bytes after the bundle are not listed", self.after))
    }
}

/// Fields one after another and big-endian, from a header or from the unpacked
/// list of the files.
struct Big<R> {
    input: R,
    at: u64,
}

impl<R: Read> Big<R> {
    fn new(input: R) -> Self {
        Self { input, at: 0 }
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], ArchiveError> {
        let mut bytes = [0; N];
        self.input
            .read_exact(&mut bytes)
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::UnexpectedEof => {
                    invalid(NAME, "its header or the list of the files is cut short")
                }
                _ => damaged(NAME, error),
            })?;
        self.at += N as u64;
        Ok(bytes)
    }

    fn u16(&mut self) -> Result<u16, ArchiveError> {
        Ok(u16::from_be_bytes(self.array()?))
    }

    fn u32(&mut self) -> Result<u32, ArchiveError> {
        Ok(u32::from_be_bytes(self.array()?))
    }

    fn u64(&mut self) -> Result<u64, ArchiveError> {
        Ok(u64::from_be_bytes(self.array()?))
    }

    /// The bytes before the next NUL.
    fn text(&mut self, most: usize) -> Result<Vec<u8>, ArchiveError> {
        let mut text = Vec::new();
        loop {
            let [byte] = self.array()?;
            if byte == 0 {
                return Ok(text);
            }
            if text.len() == most {
                return Err(invalid(NAME, "a name is too long"));
            }
            text.push(byte);
        }
    }
}

pub(super) fn open(
    opening: Opening<'_>,
    mut reader: BudgetReader,
) -> Result<OpenedArchive, ArchiveError> {
    let mut head = vec![0; reader.len().min(HEAD) as usize];
    reader.read_at(0, &mut head)?;
    if head.starts_with(WEB_DATA) {
        return web_data(opening, reader);
    }
    let mut fields = Big::new(head.as_slice());
    let signature = String::from_utf8_lossy(&fields.text(WEB_DATA.len())?).into_owned();
    let version = fields.u32()?;
    let bundle = format!("{signature} {version}");
    // The first one is the oldest player that can read the bundle.
    fields.text(MAX_VERSION)?;
    let engine = String::from_utf8_lossy(&fields.text(MAX_VERSION)?).into_owned();
    let unity = Unity {
        bundle,
        engine,
        ..Unity::default()
    };
    match (signature.as_str(), version) {
        ("UnityFS", 6..=9) => file_system(opening, reader, fields, unity, version),
        ("UnityRaw", 1..=3) => older(opening, reader, fields, unity, false),
        ("UnityWeb", 1..=3) => older(opening, reader, fields, unity, true),
        _ => Err(unsupported(
            NAME,
            format_args!(
                "{} is not a version that ArcForge reads. It reads UnityFS 6 to 9, and UnityRaw and UnityWeb 1 to 3",
                unity.bundle
            ),
        )),
    }
}

/// The numbers of a version such as `2021.3.0f1`.
fn numbers(engine: &str) -> [u32; 3] {
    let mut parts = engine.split('.').map(|part| {
        let end = part
            .find(|letter: char| !letter.is_ascii_digit())
            .unwrap_or(part.len());
        part[..end].parse().unwrap_or(0)
    });
    [(); 3].map(|()| parts.next().unwrap_or(0))
}

/// Whether the list of a bundle is encrypted. Unity China had this before the
/// alignment of the data, and used the flag that the alignment has now.
fn is_encrypted(flags: u32, engine: &str) -> bool {
    let engine = numbers(engine);
    let is_older = match engine[0] {
        // The version can be left out of a bundle.
        0 => false,
        2020 => engine < [2020, 3, 34],
        2021 => engine < [2021, 3, 2],
        2022 => engine < [2022, 1, 1],
        year => year < 2020,
    };
    let flag = if is_older { ALIGNED_DATA } else { ENCRYPTED };
    flags & flag != 0
}

/// UnityFS: a list of blocks and files, which is packed itself, and the
/// blocks.
fn file_system(
    opening: Opening<'_>,
    mut reader: BudgetReader,
    mut fields: Big<&[u8]>,
    mut unity: Unity,
    version: u32,
) -> Result<OpenedArchive, ArchiveError> {
    let length = fields.u64()?;
    let (stored, size, flags) = (fields.u32()?, fields.u32()?, fields.u32()?);
    if is_encrypted(flags, &unity.engine) {
        return Err(unsupported(
            NAME,
            "it has the encryption of Unity China. The key is not in the bundle, and ArcForge cannot take the key of a game yet",
        ));
    }
    let mut at = fields.at;
    // Some games with version 6 have the alignment of version 7.
    let engine = numbers(&unity.engine);
    if version >= 7 || (engine[0] == 2019 && engine >= [2019, 4, 15]) {
        at = at.next_multiple_of(16);
    }
    let warnings = unity.compare(length, at, reader.len());
    let end = reader.len() - unity.after;
    opening.metadata(u64::from(stored) + u64::from(size))?;
    let mut list = Block {
        at,
        stored: stored.into(),
        from: 0,
        size: size.into(),
        codec: Codec::of((flags & CODEC) as u16),
    };
    if flags & LIST_AT_END != 0 {
        list.at = end
            .checked_sub(stored.into())
            .ok_or_else(|| invalid(NAME, "the list of the files lies outside the file"))?;
    } else {
        at += u64::from(stored);
    }
    if flags & ALIGNED_DATA != 0 {
        at = at.next_multiple_of(16);
    }
    list.lzma(&mut reader)?;
    opening.limits.decoder_memory.check(list.memory())?;
    let list = list.whole(&mut reader)?;
    let mut fields = Big::new(list.as_slice());
    // A hash of the data, which Unity leaves at zeros.
    fields.array::<16>()?;
    let count = fields.u32()?;
    opening.metadata(u64::from(count) * size_of::<Block>() as u64)?;
    let (mut from, mut next) = (0_u64, at);
    for index in 0..count {
        if index.is_multiple_of(4096) {
            opening.cancel.check()?;
        }
        let (size, stored) = (fields.u32()?, fields.u32()?);
        let codec = Codec::of(fields.u16()?);
        let place = match version {
            // There is space between the blocks.
            9 => fields.u64()?.checked_add(at),
            _ => Some(next),
        };
        // It is compared with the length of the file when it is read.
        let place = place.filter(|at| at.checked_add(stored.into()).is_some());
        let mut block = Block {
            at: place.ok_or_else(|| invalid(NAME, "the place of a block is wrong"))?,
            stored: stored.into(),
            from,
            size: size.into(),
            codec,
        };
        if codec == Codec::Stored && stored != size {
            return Err(invalid(NAME, "a block that is not packed has two sizes"));
        }
        block.lzma(&mut reader)?;
        unity.push(block);
        next += u64::from(stored);
        from += u64::from(size);
    }
    unity.joined = version < 9;
    let mut files = Files::new(&opening, &unity, from);
    for index in 0..fields.u32()? {
        if index.is_multiple_of(1024) {
            opening.cancel.check()?;
        }
        let (at, size) = (fields.u64()?, fields.u64()?);
        // What kind of file it is.
        fields.u32()?;
        files.push(fields.text(MAX_NAME)?, at, size)?;
    }
    let members = files.finish();
    finish(opening, reader, unity, members, warnings)
}

/// UnityRaw and UnityWeb: one block, which starts with the list of the files.
fn older(
    opening: Opening<'_>,
    mut reader: BudgetReader,
    mut fields: Big<&[u8]>,
    mut unity: Unity,
    web: bool,
) -> Result<OpenedArchive, ArchiveError> {
    fields.u32()?;
    let at = fields.u32()?;
    fields.u32()?;
    let levels = fields.u32()?;
    if levels == 0 {
        return Err(invalid(NAME, "it has no data"));
    }
    // A game could start before it had all of the data. Each level has the
    // sizes up to such a point, and the last one those of all data.
    let last = fields.at + 8 * u64::from(levels - 1);
    let mut sizes = [0; 8];
    if last + 8 > reader.len() {
        return Err(invalid(NAME, "its header is cut short"));
    }
    reader.read_at(last, &mut sizes)?;
    let mut sizes = Big::new(&sizes[..]);
    let (stored, size) = (sizes.u32()?, sizes.u32()?);
    if !web && stored != size {
        return Err(invalid(NAME, "a block that is not packed has two sizes"));
    }
    let mut block = Block {
        at: at.into(),
        stored: stored.into(),
        from: 0,
        size: size.into(),
        codec: if web {
            Codec::Lzma {
                head: OLD_LZMA_HEAD,
                properties: 0,
                window: 0,
            }
        } else {
            Codec::Stored
        },
    };
    block.lzma(&mut reader)?;
    opening.limits.decoder_memory.check(block.memory())?;
    unity.push(block);
    let warnings = unity.compare(block.at + block.stored, 0, reader.len());
    let mut stream = Stream::new(0, &block, &reader)?;
    let mut files = Files::new(&opening, &unity, size.into());
    let mut fields = Big::new(BufReader::with_capacity(4096, &mut stream));
    for index in 0..fields.u32()? {
        if index.is_multiple_of(1024) {
            opening.cancel.check()?;
        }
        let name = fields.text(MAX_NAME)?;
        let (at, size) = (fields.u32()?, fields.u32()?);
        files.push(name, at.into(), size.into())?;
    }
    let members = files.finish();
    drop(fields);
    reader.account_archive_reads(stream.input.taken())?;
    finish(opening, reader, unity, members, warnings)
}

/// The data of a build for the web: a table and the files as they are. Unlike
/// the bundles it is little-endian.
fn web_data(opening: Opening<'_>, mut reader: BudgetReader) -> Result<OpenedArchive, ArchiveError> {
    let length = reader.len();
    let start = WEB_DATA.len() as u64;
    let end = Fields::new(&mut reader, start, length, SUBJECT)?.u32()?;
    let mut unity = Unity {
        bundle: "UnityWebData 1.0".into(),
        ..Unity::default()
    };
    unity.push(Block {
        at: 0,
        stored: length,
        from: 0,
        size: length,
        codec: Codec::Stored,
    });
    let mut files = Files::new(&opening, &unity, length);
    let mut fields = Fields::new(&mut reader, start + 4, end.into(), SUBJECT)?;
    let mut index = 0_u32;
    while fields.at() < fields.end() {
        if index.is_multiple_of(1024) {
            opening.cancel.check()?;
        }
        index += 1;
        let (at, size) = (fields.u32()?, fields.u32()?);
        let name = fields.u32()?;
        let name = fields.bytes(name.into(), MAX_NAME)?;
        files.push(name, at.into(), size.into())?;
    }
    let members = files.finish();
    drop(fields);
    finish(opening, reader, unity, members, Vec::new())
}

/// Collects the files of a bundle.
struct Files<'a> {
    list: List<'a, Option<u64>>,
    unity: &'a Unity,
    /// The size of the unpacked data.
    total: u64,
}

impl<'a> Files<'a> {
    fn new(opening: &Opening<'a>, unity: &'a Unity, total: u64) -> Self {
        Self {
            list: List::new(opening.limits),
            unity,
            total,
        }
    }

    fn push(&mut self, name: Vec<u8>, at: u64, size: u64) -> Result<(), ArchiveError> {
        let end = at
            .checked_add(size)
            .ok_or_else(|| invalid(NAME, "the place of a file is wrong"))?;
        let place = (end <= self.total).then_some(at);
        let codec = self.unity.codec(place, size);
        let range = self.unity.blocks_of(place, size);
        self.list.push(Member {
            name,
            size,
            packed: size,
            at: self
                .unity
                .blocks
                .get(range.start)
                .map_or(0, |block| block.at),
            sums: Sums::default(),
            codec: Some(codec.name().into()),
            encrypted: codec == Codec::Encrypted,
            refusal: codec.refusal(),
            body: place,
        })
    }

    /// The files in the order of their data, in which LZMA is unpacked once
    /// for all of them.
    fn finish(self) -> Vec<Member<Option<u64>>> {
        let mut members = self.list.members;
        members.sort_by_key(|member| member.body.unwrap_or(u64::MAX));
        members
    }
}

fn finish(
    opening: Opening<'_>,
    reader: BudgetReader,
    unity: Unity,
    members: Vec<Member<Option<u64>>>,
    warnings: Vec<String>,
) -> Result<OpenedArchive, ArchiveError> {
    let facts = [unity.blocks.len() as u64, unity.after];
    let read = reader.bytes_read();
    opening.finish(
        Archive {
            kind: unity,
            members,
            warnings,
        },
        &facts,
        read,
    )
}
