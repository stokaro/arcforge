//! Where a Setup program keeps its files: after the last section of the
//! program, in one of five layouts. Each is read from its start, record
//! after record. Nothing is searched for.

use std::io::{self, BufReader, Read};

use crate::archive::provider::BudgetReader;
use crate::archive::views::{pe_header, pe_offset};
use crate::archive::{ArchiveError, ArchiveLimits};

const STREAM: &[u8; 14] = b"ISSetupStream\0";
const RECORDS: &[u8; 14] = b"InstallShield\0";
/// The signature, the number of files, a type and what is not known.
const HEADER: usize = 46;
/// The types that the known headers have.
const LAST_TYPE: u32 = 4;
/// A record of [`Layout::Records`], and the name at its start.
const RECORD: usize = 312;
const RECORD_NAME: usize = 260;
/// The file is coded with its name, or each block of it is.
const CODED: u32 = 2;
const CODED_BLOCKS: u32 = 4;
const KNOWN: u32 = CODED | CODED_BLOCKS;
/// Bytes of a name, of UTF-16 in [`Layout::Stream`].
const MAX_NAME: u32 = 1040;
/// The most that a layout with a count can have.
const MAX_FILES: usize = u16::MAX as usize;
/// Records are read ahead by this much. Most of a file is skipped.
const AHEAD: usize = 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Layout {
    /// `ISSetupStream`, with names in UTF-16.
    Stream,
    /// `InstallShield`, with records of one length.
    Records,
    /// A Microsoft cabinet after coded settings.
    Web,
    /// Files with names in a code that is not known.
    Coded,
    /// Files with a name, a path, a version and a size as text.
    Text,
}

impl Layout {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Stream => "ISSetupStream",
            Self::Records => "InstallShield",
            Self::Web => "PackageForTheWeb",
            Self::Coded => "List with coded names",
            Self::Text => "List of files",
        }
    }
}

#[derive(Clone, Debug)]
pub(super) enum Name {
    Utf8(Vec<u8>),
    /// In a code page that is not recorded.
    Bytes(Vec<u8>),
    /// The setup does not say, or nobody can read it.
    Made(String),
}

/// What the stored bytes of a file are changed with.
#[derive(Clone, Debug)]
pub(super) struct Code {
    pub key: Vec<u8>,
    /// The key starts again with each block of 1,024 bytes.
    pub blocks: bool,
}

#[derive(Clone, Debug)]
pub(super) struct Member {
    pub name: Name,
    pub at: u64,
    pub length: u64,
    pub code: Option<Code>,
    /// The bytes are a zlib stream.
    pub deflated: bool,
    /// Flags that nobody has described.
    pub unknown: u32,
}

/// The files of a Setup program.
#[derive(Debug)]
pub(super) struct Payload {
    pub layout: Layout,
    pub start: u64,
    pub members: Vec<Member>,
    /// Why the list ended early.
    pub damage: Option<String>,
    /// The bytes after the last file.
    pub rest: u64,
}

/// Why a walk over records stopped.
enum Stop {
    /// The bytes are not records of this layout.
    Shape,
    /// More files than are listed.
    Full,
    Failed(ArchiveError),
}

impl From<ArchiveError> for Stop {
    fn from(error: ArchiveError) -> Self {
        Self::Failed(error)
    }
}

impl From<io::Error> for Stop {
    fn from(error: io::Error) -> Self {
        Self::Failed(error.into())
    }
}

/// Where the bytes after the program are.
#[derive(Clone, Copy, Debug)]
struct Span {
    start: u64,
    end: u64,
    /// A signature follows, which starts at a multiple of 8.
    signed: bool,
}

/// Reads records one after another and skips what is between them.
struct Records<'a> {
    reader: BufReader<&'a mut BudgetReader>,
    at: u64,
    span: Span,
    limits: &'a ArchiveLimits,
    metadata: u64,
    members: Vec<Member>,
}

impl<'a> Records<'a> {
    fn new(
        reader: &'a mut BudgetReader,
        span: Span,
        limits: &'a ArchiveLimits,
    ) -> Result<Self, ArchiveError> {
        let mut reader = BufReader::with_capacity(AHEAD, reader);
        io::Seek::seek(&mut reader, io::SeekFrom::Start(span.start))?;
        Ok(Self {
            reader,
            at: span.start,
            span,
            limits,
            metadata: 0,
            members: Vec::new(),
        })
    }

    fn left(&self) -> u64 {
        self.span.end - self.at
    }

    fn bytes(&mut self, count: usize) -> Result<Vec<u8>, Stop> {
        if count as u64 > self.left() {
            return Err(Stop::Shape);
        }
        let mut bytes = vec![0; count];
        self.reader.read_exact(&mut bytes)?;
        self.at += count as u64;
        Ok(bytes)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Stop> {
        if N as u64 > self.left() {
            return Err(Stop::Shape);
        }
        let mut bytes = [0; N];
        self.reader.read_exact(&mut bytes)?;
        self.at += N as u64;
        Ok(bytes)
    }

    fn u32(&mut self) -> Result<u32, Stop> {
        self.array().map(u32::from_le_bytes)
    }

    /// Text up to a NUL, of at most `most` bytes.
    fn text(&mut self, most: usize) -> Result<Vec<u8>, Stop> {
        let mut text = Vec::new();
        loop {
            match self.array::<1>()? {
                [0] => return Ok(text),
                [byte] if text.len() < most => text.push(byte),
                _ => return Err(Stop::Shape),
            }
        }
    }

    fn skip(&mut self, count: u64) -> Result<(), Stop> {
        if count > self.left() {
            return Err(Stop::Shape);
        }
        // Files are less than 2^63 bytes on every system.
        let by = i64::try_from(count).map_err(|_| Stop::Shape)?;
        self.reader.seek_relative(by)?;
        self.at += count;
        Ok(())
    }

    /// The next `length` bytes are the data of a file.
    fn member(&mut self, name: Name, length: u64) -> Result<&mut Member, Stop> {
        self.reader.get_ref().check()?;
        let bytes = match &name {
            Name::Utf8(name) | Name::Bytes(name) => name.len(),
            Name::Made(name) => name.len(),
        };
        self.metadata += (size_of::<Member>() + 2 * bytes) as u64;
        if self.members.len() >= MAX_FILES
            || self.members.len() as u64 >= self.limits.max_entries
            || self.metadata > self.limits.max_metadata_bytes
        {
            return Err(Stop::Full);
        }
        let at = self.at;
        self.skip(length)?;
        self.members.push(Member {
            name,
            at,
            length,
            code: None,
            deflated: false,
            unknown: 0,
        });
        Ok(self.members.last_mut().expect("just added"))
    }

    /// Whether the files end here. Zeros can follow up to the signature.
    fn finished(&mut self) -> Result<bool, Stop> {
        let left = self.left();
        if left == 0 {
            return Ok(true);
        }
        if !self.span.signed || self.at.next_multiple_of(8) != self.span.end {
            return Ok(false);
        }
        let padding = self.bytes(left as usize)?;
        if padding.iter().all(|&byte| byte == 0) {
            return Ok(true);
        }
        self.reader.seek_relative(-(left as i64))?;
        self.at -= left;
        Ok(false)
    }

    /// The files after a header with a signature.
    fn signed_list(&mut self, layout: Layout, count: u16, kind: u32) -> Result<(), Stop> {
        for _ in 0..count {
            let (name, flags, length, deflated) = if layout == Layout::Stream {
                let name = self.u32()?;
                let flags = self.u32()?;
                self.skip(2)?;
                let length = self.u32()?;
                self.skip(8)?;
                let deflated = u16::from_le_bytes(self.array()?) != 0;
                if kind == 4 {
                    self.skip(24)?;
                }
                if !(2..=MAX_NAME).contains(&name) || name % 2 != 0 {
                    return Err(Stop::Shape);
                }
                let name = self.bytes(name as usize)?;
                let (units, _) = name.as_chunks::<2>();
                let units = units.iter().map(|&unit| u16::from_le_bytes(unit));
                let name: String = char::decode_utf16(units.take_while(|&unit| unit != 0))
                    .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
                    .collect();
                (Name::Utf8(name.into_bytes()), flags, length, deflated)
            } else {
                let record = self.array::<RECORD>()?;
                let field = |at: usize| {
                    u32::from_le_bytes(record[at..at + 4].try_into().expect("four bytes"))
                };
                let end = record[..RECORD_NAME].iter().position(|&byte| byte == 0);
                let name = record[..end.ok_or(Stop::Shape)?].to_vec();
                let deflated = record[280..282] != [0, 0];
                (Name::Bytes(name), field(260), field(268), deflated)
            };
            let (Name::Utf8(bytes) | Name::Bytes(bytes)) = &name else {
                return Err(Stop::Shape);
            };
            if bytes.is_empty() {
                return Err(Stop::Shape);
            }
            // The key is the name of the file.
            let code = (flags & KNOWN != 0).then(|| Code {
                key: bytes
                    .iter()
                    .zip([0x13, 0x35, 0x86, 0x07].into_iter().cycle())
                    .map(|(byte, with)| byte ^ with)
                    .collect(),
                blocks: flags & CODED_BLOCKS != 0,
            });
            let member = self.member(name, length.into())?;
            member.code = code;
            member.deflated = deflated;
            member.unknown = flags & !KNOWN;
        }
        Ok(())
    }

    /// The length of the settings, the settings, and a cabinet that says
    /// that it ends where the bytes end.
    fn web(&mut self) -> Result<(), Stop> {
        let settings = self.u32()?;
        self.skip(settings.into())?;
        let cabinet = self.at;
        let head = self.array::<12>()?;
        if !head.starts_with(b"MSCF\0\0\0\0") {
            return Err(Stop::Shape);
        }
        let length = u32::from_le_bytes([head[8], head[9], head[10], head[11]]);
        let rest = u64::from(length).checked_sub(12).ok_or(Stop::Shape)?;
        self.member(Name::Made("package.cab".into()), rest)?;
        let member = self.members.last_mut().expect("just added");
        member.at = cabinet;
        member.length = length.into();
        self.ends()
    }

    /// For each file the length of its name, the coded name, four bytes that
    /// are not known, its size and its data. A zero ends a group of files.
    fn coded(&mut self) -> Result<(), Stop> {
        let mut grouped = false;
        while !self.finished()? {
            let name = self.u32()?;
            if name == 0 && std::mem::take(&mut grouped) {
                continue;
            }
            if !(1..=520).contains(&name) {
                return Err(Stop::Shape);
            }
            self.skip(name.into())?;
            // This is a cut file of the layout with a cabinet.
            if self.array::<4>()? == *b"MSCF" {
                return Err(Stop::Shape);
            }
            let size = self.u32()?;
            let number = self.members.len() + 1;
            self.member(Name::Made(format!("member-{number}")), size.into())?;
            grouped = true;
        }
        self.not_empty()
    }

    fn text_list(&mut self) -> Result<(), Stop> {
        while !self.finished()? {
            self.text(260)?;
            let path = self.text(520)?;
            self.text(64)?;
            let size = self.text(20)?;
            let size = std::str::from_utf8(&size)
                .ok()
                .filter(|size| !size.is_empty() && size.bytes().all(|byte| byte.is_ascii_digit()));
            let size = size.and_then(|size| size.parse().ok());
            if path.is_empty() {
                return Err(Stop::Shape);
            }
            self.member(Name::Bytes(path), size.ok_or(Stop::Shape)?)?;
        }
        self.not_empty()
    }

    fn ends(&mut self) -> Result<(), Stop> {
        self.finished()?.then_some(()).ok_or(Stop::Shape)
    }

    fn not_empty(&self) -> Result<(), Stop> {
        (!self.members.is_empty()).then_some(()).ok_or(Stop::Shape)
    }
}

/// The signature that a layout starts with.
struct Signature {
    layout: Layout,
    count: u16,
    kind: u32,
}

/// `None` when there is none, or it is one of a program without files.
fn signature(records: &mut Records<'_>) -> Result<Option<Signature>, ArchiveError> {
    let head = match records.array::<HEADER>() {
        Ok(head) => head,
        Err(Stop::Failed(error)) => return Err(error),
        Err(_) => return Ok(None),
    };
    let layout = if head.starts_with(STREAM) {
        Layout::Stream
    } else if head.starts_with(RECORDS) {
        Layout::Records
    } else {
        return Ok(None);
    };
    let count = u16::from_le_bytes([head[14], head[15]]);
    let kind = u32::from_le_bytes([head[16], head[17], head[18], head[19]]);
    Ok((count > 0).then_some(Signature {
        layout,
        count,
        kind,
    }))
}

/// Where the files of the program in `reader` start. `None` when it has none
/// of the five layouts after its last section. A signature is enough, so
/// that the open can say what is wrong after it.
pub(super) fn start(
    reader: &mut BudgetReader,
    limits: &ArchiveLimits,
) -> Result<Option<u64>, ArchiveError> {
    let Some(span) = after_sections(reader, limits)? else {
        return Ok(None);
    };
    if signature(&mut Records::new(reader, span, limits)?)?.is_some() {
        return Ok(Some(span.start));
    }
    Ok(without_signature(reader, span, limits)?.map(|payload| payload.start))
}

/// The files of the program in `reader`.
pub(super) fn find(
    reader: &mut BudgetReader,
    limits: &ArchiveLimits,
) -> Result<Option<Payload>, ArchiveError> {
    let Some(span) = after_sections(reader, limits)? else {
        return Ok(None);
    };
    let mut records = Records::new(reader, span, limits)?;
    let Some(Signature {
        layout,
        count,
        kind,
    }) = signature(&mut records)?
    else {
        return without_signature(reader, span, limits);
    };
    if kind > LAST_TYPE {
        return Err(ArchiveError::Unsupported(format!(
            "InstallShield setup data of type {kind}"
        )));
    }
    let mut damage = None;
    match records.signed_list(layout, count, kind) {
        Ok(()) => {}
        Err(Stop::Failed(error)) => return Err(error),
        Err(Stop::Full) => {
            return Err(ArchiveError::LimitExceeded(
                "InstallShield setup entries".into(),
            ));
        }
        Err(Stop::Shape) => {
            damage = Some(format!(
                "the record of file {} of {count}, near byte {}, is not valid, and nothing after it is listed",
                records.members.len() + 1,
                records.at
            ));
        }
    }
    let rest = match records.finished() {
        Ok(true) => 0,
        Err(Stop::Failed(error)) => return Err(error),
        _ => records.left(),
    };
    Ok(Some(Payload {
        layout,
        start: span.start,
        members: records.members,
        damage,
        rest,
    }))
}

/// The layouts that nothing marks. Each is taken only when its records end
/// exactly where the bytes end.
fn without_signature(
    reader: &mut BudgetReader,
    span: Span,
    limits: &ArchiveLimits,
) -> Result<Option<Payload>, ArchiveError> {
    for layout in [Layout::Web, Layout::Coded, Layout::Text] {
        let mut records = Records::new(reader, span, limits)?;
        let read = match layout {
            Layout::Web => records.web(),
            Layout::Coded => records.coded(),
            _ => records.text_list(),
        };
        match read {
            Ok(()) => {
                return Ok(Some(Payload {
                    layout,
                    start: span.start,
                    members: records.members,
                    damage: None,
                    rest: 0,
                }));
            }
            Err(Stop::Failed(error)) => return Err(error),
            Err(Stop::Shape | Stop::Full) => {}
        }
    }
    Ok(None)
}

/// The bytes between the last section of a program and its signature or the
/// end of the file. `None` when there are none, or it is no PE program.
fn after_sections(
    reader: &mut BudgetReader,
    limits: &ArchiveLimits,
) -> Result<Option<Span>, ArchiveError> {
    let length = reader.len();
    let whole = |start| Span {
        start,
        end: length,
        signed: false,
    };
    let mut read = |at: u64, count: usize| -> Result<Option<Vec<u8>>, ArchiveError> {
        if at.checked_add(count as u64).is_none_or(|end| end > length) {
            return Ok(None);
        }
        match Records::new(reader, whole(at), limits)?.bytes(count) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(Stop::Failed(error)) => Err(error),
            Err(_) => Ok(None),
        }
    };
    let Some(offset) = read(0, 64)?.as_deref().and_then(pe_offset) else {
        return Ok(None);
    };
    let Some(header) = read(offset, 26)?.filter(|header| pe_header(header)) else {
        return Ok(None);
    };
    let word = |at: usize| u16::from_le_bytes([header[at], header[at + 1]]);
    let optional = offset + 24;
    let table = optional + u64::from(word(20));
    let field = |bytes: &[u8], at: usize| {
        u64::from(u32::from_le_bytes(
            bytes[at..at + 4].try_into().expect("four bytes"),
        ))
    };
    let Some(sections) = read(table, 40 * usize::from(word(6)))? else {
        return Ok(None);
    };
    let start = sections
        .chunks(40)
        .map(|section| (field(section, 20), field(section, 16)))
        .filter(|&(_, size)| size > 0)
        .map(|(at, size)| at + size)
        .max()
        .unwrap_or(table + sections.len() as u64);
    if start >= length {
        return Ok(None);
    }
    // The certificate table is the fifth data directory, after how many
    // there are. It is at the end of a signed file.
    let directories = if word(24) == 0x20b { 112 } else { 96 };
    let mut span = whole(start);
    if word(20) >= directories + 5 * 8
        && let Some(fields) = read(optional + u64::from(directories) - 4, 4 + 5 * 8)?
        && field(&fields, 0) >= 5
    {
        let (at, size) = (field(&fields, 36), field(&fields, 40));
        if size > 0 && at >= start && at + size == length {
            span.end = at;
            span.signed = true;
        }
    }
    Ok((span.end > span.start).then_some(span))
}
