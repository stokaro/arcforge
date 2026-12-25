//! CreateInstall setups. The Gentee launcher states the length of all that
//! follows it, and the last part is a GEA archive. The layout follows the
//! MIT sources of gentee/c-gentee (`launcher.c`, `geacommon.g`, `gead.g` and
//! `geadfile.g`), which have GEA 1. The 64-bit fields of GEA 2 are by
//! observation. See `docs/reference/gentee.md`.

use std::io::{self, Read, Seek, SeekFrom};

use super::{
    CREATEINSTALL_NAME as NAME, Checked, Fields, Kind, LZGE, Member, Opening, STORED, Setup, Work,
    Written, invalid, lzge, subject, unsupported,
};
use crate::archive::members::CHUNK;
use crate::archive::program::Span;
use crate::archive::provider::BudgetReader;
use crate::archive::registry::OpenedArchive;
use crate::archive::{ArchiveError, FormatDetail};

/// The record in the launcher, which has its own offset. A copy of the text
/// is no record.
const RECORD: &[u8; 16] = b"Gentee Launcher\0";
const RECORD_LENGTH: usize = 49;
/// A name in the manifest of older launchers, which have no record.
const OLD: &[u8] = b"Gentee.Installer.";
/// The launcher has its record in the first 10 KB.
const SCAN: u64 = 256 * 1024;
const MAX_PARTS: usize = 8;

const MAGIC: &[u8; 4] = b"GEA\0";
const HAS_PASSWORDS: u32 = 1;
const PACKED_TABLE: u32 = 2;
/// The most that the table of the files unpacks to. Real ones have less than
/// 100 KB.
const MAX_TABLE: u64 = 64 << 20;
const MAX_NAME: usize = 1024;

const HAS_ATTRIBUTES: u16 = 0x01;
const HAS_FOLDER: u16 = 0x10;
const HAS_VERSION: u16 = 0x20;
const HAS_GROUP: u16 = 0x40;
const HAS_PASSWORD: u16 = 0x80;
/// The attribute of a folder.
const DIRECTORY: u32 = 0x10;

/// A block starts with its order and its length.
const BLOCK_HEADER: u64 = 9;
/// LZGE that goes on with the data before it.
const CONTINUED: u8 = 0x10;

/// A program that was recognized.
pub(super) enum Launcher {
    /// It has a record.
    Current { archive: u64, end: u64 },
    /// Of 2003 or about.
    Old { start: u64 },
}

impl Launcher {
    pub(super) fn start(&self) -> u64 {
        match self {
            Self::Current { archive, .. } => *archive,
            Self::Old { start } => *start,
        }
    }
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn find(bytes: &[u8], text: &[u8], from: usize) -> Option<usize> {
    let bytes = bytes.get(from..)?;
    let at = bytes.windows(text.len()).position(|part| part == text)?;
    Some(from + at)
}

pub(super) fn launcher(
    reader: &mut BudgetReader,
    span: Span,
) -> Result<Option<Launcher>, ArchiveError> {
    let mut program = vec![0; span.start.min(SCAN) as usize];
    reader.read_at(0, &mut program)?;
    let mut from = 0;
    while let Some(at) = find(&program, RECORD, from) {
        from = at + 1;
        let Some(record) = program.get(at..at + RECORD_LENGTH + 8 * MAX_PARTS) else {
            break;
        };
        if u32_at(record, 45) as usize != at || u64::from(u32_at(record, 16)) != span.start {
            continue;
        }
        let parts = usize::from(record[25]);
        if parts == 0 || parts > MAX_PARTS {
            continue;
        }
        let mut archive = span.start;
        let mut end = span.start;
        for &part in record[RECORD_LENGTH..].as_chunks().0.iter().take(parts) {
            archive = end;
            end = end.saturating_add(u64::from_le_bytes(part));
        }
        if end as u32 != u32_at(record, 20) {
            continue;
        }
        let mut magic = [0; 4];
        if archive.checked_add(4).is_none_or(|magic| magic > span.end) {
            return Ok(None);
        }
        reader.read_at(archive, &mut magic)?;
        // Other programs in the Gentee language have the record, too.
        return Ok((magic == *MAGIC).then_some(Launcher::Current { archive, end }));
    }
    Ok(find(&program, OLD, 0).map(|_| Launcher::Old { start: span.start }))
}

/// Where the data of the files is. The writer moves its end to the front.
#[derive(Clone, Copy, Debug)]
struct Data {
    at: u64,
    moved: u64,
    length: u64,
}

/// Bytes of the data in the order in which they were written.
struct Stream<'a> {
    reader: &'a mut BudgetReader,
    data: Data,
    at: u64,
    end: u64,
}

impl Read for Stream<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let Data { at, moved, length } = self.data;
        let first = length - moved;
        let (from, until) = if self.at < first {
            (at + moved + self.at, self.end.min(first))
        } else {
            (at + self.at - first, self.end)
        };
        let count = buffer
            .len()
            .min(usize::try_from(until - self.at).unwrap_or(usize::MAX));
        if count == 0 {
            return Ok(0);
        }
        self.reader.seek(SeekFrom::Start(from))?;
        let count = self.reader.read(&mut buffer[..count])?;
        if count == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.at += count as u64;
        Ok(count)
    }
}

impl Data {
    fn stream<'a>(self, reader: &'a mut BudgetReader, at: u64, end: u64) -> Stream<'a> {
        Stream {
            reader,
            data: self,
            at,
            end,
        }
    }
}

/// What is known of a file besides its name and sizes.
#[derive(Debug, Default)]
pub(super) struct Body {
    /// Where its blocks start in the data.
    at: u64,
    attributes: u32,
    version: Option<(u32, u32)>,
    group: u32,
    password: u32,
    /// The first file of the chain that its first block goes on with.
    chain: Option<usize>,
    /// The bytes of the files before it in the chain.
    before: u64,
}

#[derive(Debug)]
pub(super) struct CreateInstall {
    data: Data,
    created: u64,
    /// The most that one block unpacks to, and what it can refer to before.
    block: u64,
    solid: u64,
}

#[derive(Default)]
pub(super) struct State {
    /// What the next LZGE data can refer to.
    window: Vec<u8>,
    /// The file after the ones in the window.
    next: Option<usize>,
    /// A file that does not decode, and the first one of its chain. The
    /// files after it in the chain refer to its data.
    damaged: Option<(usize, usize)>,
}

struct Block {
    order: u8,
    /// Where its data is.
    at: u64,
    length: u64,
}

impl Block {
    fn method(&self) -> u8 {
        self.order >> 4
    }

    /// The block at `at` of a file whose data ends at `end`.
    fn read(
        reader: &mut BudgetReader,
        data: Data,
        at: u64,
        end: u64,
    ) -> Result<Self, ArchiveError> {
        let outside = || invalid(NAME, "a block runs past the data of its file");
        if end - at < BLOCK_HEADER {
            return Err(outside());
        }
        let mut header = [0; BLOCK_HEADER as usize];
        data.stream(reader, at, end).read_exact(&mut header)?;
        let length = u64::from_le_bytes(header[1..].try_into().expect("eight bytes"));
        let at = at + BLOCK_HEADER;
        if length > end - at {
            return Err(outside());
        }
        Ok(Self {
            // The highest bit marks the first block of a file.
            order: header[0] & 0x7f,
            at,
            length,
        })
    }
}

impl CreateInstall {
    /// How much a block gives, when `left` bytes of its file are missing.
    fn output(&self, block: &Block, left: u64) -> Result<u64, ArchiveError> {
        let size = if block.method() == 0 {
            block.length
        } else {
            left.min(self.block)
        };
        if size == 0 || size > left {
            return Err(invalid(NAME, "a block has a size that does not fit"));
        }
        Ok(size)
    }

    /// Decode a file and leave in `window` what the next one can refer to.
    fn unpack(
        &self,
        member: &Member<Body>,
        window: &mut Vec<u8>,
        reader: &mut BudgetReader,
        take: &mut dyn FnMut(&[u8]) -> Result<(), ArchiveError>,
    ) -> Result<(), ArchiveError> {
        let mut at = member.body.at;
        let end = at + member.packed;
        let mut left = member.size;
        while left > 0 {
            reader.check()?;
            let block = Block::read(reader, self.data, at, end)?;
            let size = self.output(&block, left)?;
            at = block.at + block.length;
            left -= size;
            if block.order != CONTINUED {
                window.clear();
            }
            let mut stream = self.data.stream(reader, block.at, at);
            match block.method() {
                0 => {
                    let mut chunk = vec![0; size.min(CHUNK as u64) as usize];
                    let mut rest = size;
                    while rest > 0 {
                        let count = rest.min(CHUNK as u64) as usize;
                        stream.read_exact(&mut chunk[..count])?;
                        take(&chunk[..count])?;
                        rest -= count as u64;
                    }
                }
                1 => {
                    if window.len() as u64 + size > self.block + self.solid {
                        let keep = usize::try_from(self.solid).unwrap_or(usize::MAX);
                        window.drain(..window.len().saturating_sub(keep));
                    }
                    let size = size as usize;
                    window
                        .try_reserve_exact(size)
                        .map_err(|_| ArchiveError::LimitExceeded("decoder memory".into()))?;
                    lzge::decode(&mut stream, window, window.len() + size, take)?;
                }
                _ => return Err(invalid(NAME, "a block has an unknown method")),
            }
        }
        Ok(())
    }
}

impl Kind for CreateInstall {
    const NAME: &'static str = NAME;
    const FORMAT: &'static str = super::CREATEINSTALL;
    type Body = Body;
    type State = State;

    fn work(&self, member: &Member<Body>) -> Work {
        let before = member.body.before;
        let window = if member.codec.as_deref() == Some(LZGE) {
            (self.block + self.solid).min(before.saturating_add(member.size))
        } else {
            0
        };
        Work {
            memory: window,
            before,
        }
    }

    fn decode(
        setup: &Setup<Self>,
        index: usize,
        state: &mut State,
        reader: &mut BudgetReader,
        output: &mut Checked<'_>,
    ) -> Result<(), ArchiveError> {
        let member = &setup.members[index];
        if member.size == 0 {
            // It leaves the window as it is.
            if state.next == Some(index) {
                state.next = Some(index + 1);
            }
            return Ok(());
        }
        let next = state.next.take();
        let start = match (member.body.chain, next) {
            (Some(chain), Some(next)) if chain < next && next <= index => next,
            (chain, _) => {
                state.window.clear();
                chain.unwrap_or(index)
            }
        };
        let first = member.body.chain.unwrap_or(index);
        if let Some((chain, damaged)) = state.damaged
            && chain == first
            && damaged < index
        {
            return Err(invalid(NAME, "a file that it refers to is damaged"));
        }
        for at in start..=index {
            let unpacked = setup.kind.unpack(
                &setup.members[at],
                &mut state.window,
                reader,
                &mut |bytes| {
                    if at == index {
                        output.take(bytes)
                    } else {
                        output.pass(bytes.len() as u64)
                    }
                },
            );
            if matches!(unpacked, Err(ArchiveError::InvalidArchive(_))) {
                state.damaged = Some((first, at));
            }
            unpacked?;
        }
        state.next = Some(index + 1);
        Ok(())
    }

    fn details(&self, member: Option<&Member<Body>>) -> Vec<FormatDetail> {
        let mut details = Vec::new();
        let mut detail = |label, value: String| details.push(FormatDetail::new(label, value));
        match member {
            None => {
                detail("Archive", "GEA 2".into());
                if let Some(created) = windows_time(self.created) {
                    detail("Created", created);
                }
            }
            Some(member) => {
                let body = &member.body;
                let attributes = attributes(body.attributes);
                if !attributes.is_empty() {
                    detail("Attributes", attributes);
                }
                if let Some((high, low)) = body.version {
                    detail(
                        "File version",
                        format!(
                            "{}.{}.{}.{}",
                            high >> 16,
                            high & 0xffff,
                            low >> 16,
                            low & 0xffff
                        ),
                    );
                }
                if body.group != 0 {
                    detail("Group", body.group.to_string());
                }
            }
        }
        details
    }

    fn checks(&self) -> Vec<String> {
        vec!["Each file has a CRC-32, which is compared when the file is read.".into()]
    }

    fn unlisted(&self) -> String {
        "the program of the installer and the parts that it needs for itself are not listed".into()
    }
}

fn windows_time(ticks: u64) -> Option<String> {
    (ticks != 0)
        .then(|| crate::archive::tar::part::utc_text((ticks / 10_000_000) as i64 - 11_644_473_600))
        .flatten()
}

/// The attribute bits of Windows, in words.
fn attributes(bits: u32) -> String {
    [
        (0x01, "read-only"),
        (0x02, "hidden"),
        (0x04, "system"),
        (0x20, "archive"),
    ]
    .iter()
    .filter(|(bit, _)| bits & bit != 0)
    .map(|&(_, name)| name)
    .collect::<Vec<_>>()
    .join(", ")
}

/// The fields of the table, one after another.
struct Row<'a> {
    table: &'a [u8],
}

impl<'a> Row<'a> {
    fn array<const N: usize>(&mut self) -> Result<[u8; N], ArchiveError> {
        let (bytes, rest) = self
            .table
            .split_first_chunk::<N>()
            .ok_or_else(|| invalid(NAME, "the table of the files ends inside a record"))?;
        self.table = rest;
        Ok(*bytes)
    }

    fn u16(&mut self) -> Result<u16, ArchiveError> {
        self.array().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Result<u32, ArchiveError> {
        self.array().map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Result<u64, ArchiveError> {
        self.array().map(u64::from_le_bytes)
    }

    fn text(&mut self) -> Result<&'a [u8], ArchiveError> {
        let end = self
            .table
            .iter()
            .take(MAX_NAME)
            .position(|&byte| byte == 0)
            .ok_or_else(|| invalid(NAME, "a name in the table of the files has no end"))?;
        let text = &self.table[..end];
        self.table = &self.table[end + 1..];
        Ok(text)
    }
}

/// The files of the table. A record leaves out what did not change since the
/// record before it.
fn files(
    table: &[u8],
    opening: &Opening<'_>,
    data: Data,
) -> Result<Vec<Member<Body>>, ArchiveError> {
    let mut row = Row { table };
    let mut files = Vec::new();
    let (mut attributes, mut group, mut password) = (0, 0, 0);
    let mut folder: &[u8] = b"";
    let (mut at, mut metadata) = (0_u64, 0_u64);
    while !row.table.is_empty() {
        if files.len() as u64 >= opening.limits.max_entries {
            return Err(ArchiveError::LimitExceeded("installer entry count".into()));
        }
        let flags = row.u16()?;
        let changed = row.u64()?;
        let (size, packed) = (row.u64()?, row.u64()?);
        // The writer does not invert the CRC-32 at its end.
        let crc32 = !row.u32()?;
        if flags & HAS_ATTRIBUTES != 0 {
            attributes = row.u32()?;
        }
        let version = if flags & HAS_VERSION != 0 {
            Some((row.u32()?, row.u32()?))
        } else {
            None
        };
        if flags & HAS_GROUP != 0 {
            group = row.u32()?;
        }
        if flags & HAS_PASSWORD != 0 {
            password = row.u32()?;
        }
        let name = row.text()?;
        if flags & HAS_FOLDER != 0 {
            folder = row.text()?;
        }
        let mut full = folder.to_vec();
        if !full.is_empty() {
            full.push(b'\\');
        }
        full.extend_from_slice(name);
        metadata += (size_of::<Member<Body>>() + full.len()) as u64;
        if metadata > opening.limits.max_metadata_bytes {
            return Err(ArchiveError::LimitExceeded(
                "installer metadata bytes".into(),
            ));
        }
        let end = at
            .checked_add(packed)
            .filter(|&end| end <= data.length)
            .ok_or_else(|| {
                invalid(
                    NAME,
                    format_args!("the data of file {} runs past the archive", files.len() + 1),
                )
            })?;
        let directory = attributes & DIRECTORY != 0 && size == 0;
        files.push(Member {
            name: full,
            utf8: false,
            own: false,
            directory,
            encrypted: password != 0 && size > 0,
            size,
            packed,
            at,
            crc32: (!directory).then_some(crc32),
            codec: (!directory).then(|| STORED.into()),
            written: if changed == 0 {
                Written::Unknown
            } else {
                Written::Windows(changed)
            },
            refusal: None,
            body: Body {
                at,
                attributes,
                version,
                group,
                password,
                ..Body::default()
            },
        });
        at = end;
    }
    Ok(files)
}

/// Read the block headers of each file: they say which method it uses, and
/// whether it goes on with the file before it. A block that does not fit is
/// reported when the file is read.
fn blocks(
    kind: &CreateInstall,
    members: &mut [Member<Body>],
    opening: &Opening<'_>,
    reader: &mut BudgetReader,
) -> Result<(), ArchiveError> {
    let count = members.len() as u64;
    // The last file with data: its chain, the bytes up to its end, and
    // whether it can be read.
    let mut last: Option<(usize, u64, bool)> = None;
    for (index, member) in members.iter_mut().enumerate() {
        if index % 256 == 0 {
            opening.report(index as u64, count);
        }
        if member.size == 0 {
            continue;
        }
        let mut at = member.body.at;
        let end = at + member.packed;
        let mut left = member.size;
        let mut first = true;
        let mut continued = false;
        while left > 0 {
            let block = match Block::read(reader, kind.data, at, end) {
                Ok(block) => block,
                Err(ArchiveError::InvalidArchive(_)) => break,
                Err(error) => return Err(error),
            };
            continued |= first && block.order == CONTINUED;
            first = false;
            match block.method() {
                0 => {}
                1 => member.codec = Some(LZGE.into()),
                2 => {
                    member.codec = Some("ppmd".into());
                    member.refusal = Some(
                        "the file is compressed with PPMd, which ArcForge does not read in GEA archives".into(),
                    );
                    break;
                }
                method => {
                    member.codec = None;
                    member.refusal = Some(format!(
                        "the file uses method {method}, and ArcForge reads stored and LZGE files of GEA archives"
                    ));
                    break;
                }
            }
            match kind.output(&block, left) {
                Ok(size) => left -= size,
                Err(_) => break,
            }
            at = block.at + block.length;
        }
        if member.body.password != 0 {
            member.refusal = Some(
                "the file is encrypted with a password, and ArcForge does not decrypt GEA archives"
                    .into(),
            );
        }
        let mut chain = index;
        let mut before = 0;
        if continued {
            match last {
                Some((start, bytes, true)) => {
                    chain = start;
                    before = bytes;
                    member.body.chain = Some(start);
                    member.body.before = bytes;
                }
                _ if member.refusal.is_some() => {}
                Some((_, _, false)) => {
                    member.refusal = Some(
                        "the file goes on with the data of a file that ArcForge does not read"
                            .into(),
                    );
                }
                None => {}
            }
        }
        let bytes = before.saturating_add(member.size);
        last = Some((chain, bytes, member.refusal.is_none()));
    }
    Ok(())
}

pub(super) fn open(
    opening: Opening<'_>,
    mut reader: BudgetReader,
    launcher: Launcher,
) -> Result<OpenedArchive, ArchiveError> {
    let Launcher::Current { archive, end } = launcher else {
        return Err(unsupported(
            NAME,
            "it is from an old version, about 2003, whose archive has another layout. ArcForge reads installers with a GEA 2 archive",
        ));
    };
    if end > reader.len() {
        return Err(invalid(
            NAME,
            format_args!(
                "its program says that it ends at byte {end}, and the file has {}, so a part of it is missing",
                reader.len()
            ),
        ));
    }
    let mut fields = Fields::new(&mut reader, archive, end, subject(NAME))?;
    let other = || invalid(NAME, "the header of its archive does not fit the file");
    if fields.array()? != *MAGIC || fields.u16()? != 0 {
        return Err(other());
    }
    fields.skip(4)?;
    match fields.u16()? {
        1 => {
            return Err(unsupported(
                NAME,
                "it has a GEA 1 archive, of an older version of CreateInstall. ArcForge reads GEA 2",
            ));
        }
        2 => {}
        version => {
            return Err(unsupported(
                NAME,
                format_args!("it has a GEA archive of version {version:#x}. ArcForge reads GEA 2"),
            ));
        }
    }
    let created = fields.u64()?;
    let flags = fields.u32()?;
    if fields.u16()? != 1 {
        return Err(unsupported(
            NAME,
            "its archive has more than one volume, and ArcForge reads one",
        ));
    }
    let header = u64::from(fields.u32()?);
    let packed = fields.u64()?;
    let table = u64::from(fields.u32()?);
    let whole = fields.u64()?;
    // The sizes of the volumes.
    fields.skip(16)?;
    let moved = u64::from(fields.u32()?);
    // The memory of PPMd.
    fields.skip(1)?;
    let (block, solid) = (u64::from(fields.u8()?) << 18, u64::from(fields.u8()?) << 18);
    fields.text(260)?;
    if flags & HAS_PASSWORDS != 0 {
        let count = u64::from(fields.u16()?);
        fields.skip(4 * count)?;
    }
    let (at, body) = (fields.at(), archive + header);
    drop(fields);
    if at > body || whole != end || body.checked_add(packed) != Some(end) || moved > packed {
        return Err(other());
    }
    if table > MAX_TABLE.min(opening.limits.max_metadata_bytes) {
        return Err(ArchiveError::LimitExceeded("installer table bytes".into()));
    }
    opening.limits.decoder_memory.check(table)?;
    reader.seek(SeekFrom::Start(at))?;
    let mut stored = Read::take(&mut reader, body - at);
    let mut unpacked = Vec::new();
    if flags & PACKED_TABLE != 0 {
        lzge::decode(&mut stored, &mut unpacked, table as usize, &mut |_| Ok(()))?;
    } else {
        stored.take(table).read_to_end(&mut unpacked)?;
        if unpacked.len() as u64 != table {
            return Err(invalid(NAME, "the table of its files is cut short"));
        }
    }
    let data = Data {
        at: body,
        moved,
        length: packed,
    };
    let mut members = files(&unpacked, &opening, data)?;
    drop(unpacked);
    let kind = CreateInstall {
        data,
        created,
        block,
        solid,
    };
    blocks(&kind, &mut members, &opening, &mut reader)?;
    let opened_read = reader.bytes_read();
    opening.finish(
        Setup {
            kind,
            start: archive,
            members,
            warnings: Vec::new(),
        },
        opened_read,
    )
}
