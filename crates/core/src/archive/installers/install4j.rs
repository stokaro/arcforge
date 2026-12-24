//! install4j media. The launcher states where each part is, and the parts
//! have to meet exactly. The layout is by observation of media from
//! install4j 7 to 13; see `docs/research/installers.md`.

use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::sync::Arc;

use lzma_rust2::LzmaReader;

use super::{
    Checked, Fields, Kind, LZMA, Member, Opening, STORED, Setup, Work, Written, invalid, zipped,
};
use crate::archive::members::CHUNK;
use crate::archive::program::Span;
use crate::archive::provider::{BudgetReader, embedded};
use crate::archive::registry::OpenedArchive;
use crate::archive::source::{ReadSource, SourceSlice};
use crate::archive::stream::{lzma_lc_lp, lzma_memory};
use crate::archive::{ArchiveError, ArchiveLimits, FormatDetail, NameResolution};

const NAME: &str = "install4j";
/// Starts the table of a Windows launcher and each list of data files.
const TABLE: u32 = 0xe8e4_13d5;
/// The value with the names of the launcher's own files.
const NAMES: u32 = 2003;
/// The files of a Windows launcher are changed with this byte.
const MASK: u8 = 0x88;
/// The script of a Unix installer has 16 to 25 KB.
const SCRIPT: usize = 128 * 1024;
const TOTAL: &[u8] = b"-Dexe4j.totalDataLength=";
const TAIL: &[u8] = b"tail -c ";
/// The archive of the Java runtime at the end of a Unix installer, as the
/// script names it.
const RUNTIME: &[u8] = b"sfx_archive.tar.gz";
/// Real media have fewer than 100 of each.
const MAX_STRINGS: u32 = 65_536;
const MAX_DATA_FILES: u32 = 4096;
const MAX_NAMES: usize = 64 * 1024;

/// An installer whose launcher was recognized.
pub(super) enum Medium {
    Windows { start: u64, end: u64 },
    Unix(Script),
}

/// The two lengths of a shell script, as offsets.
pub(super) struct Script {
    /// After the last line of the script.
    start: u64,
    /// The runtime archive, which is the end of the file.
    runtime: u64,
}

impl Medium {
    pub(super) fn start(&self) -> u64 {
        match self {
            Self::Windows { start, .. } => *start,
            Self::Unix(script) => script.start,
        }
    }
}

/// The table after a Windows launcher.
pub(super) fn launcher(
    reader: &mut BudgetReader,
    span: Span,
) -> Result<Option<Medium>, ArchiveError> {
    let mut head = [0; 8];
    if span.end - span.start < 20 {
        return Ok(None);
    }
    reader.read_at(span.start, &mut head)?;
    let table = [TABLE.to_le_bytes(), 1_u32.to_le_bytes()].concat();
    Ok((head[..] == table[..]).then_some(Medium::Windows {
        start: span.start,
        end: span.end,
    }))
}

/// The script of a Unix installer names both lengths: of all that follows
/// the script, and of the runtime archive at the end of the file.
pub(super) fn script(reader: &mut BudgetReader) -> Result<Option<Medium>, ArchiveError> {
    let length = reader.len();
    let mut head = [0; 2];
    if length < 64 {
        return Ok(None);
    }
    reader.read_at(0, &mut head)?;
    if head != *b"#!" {
        return Ok(None);
    }
    let mut script = vec![0; usize::try_from(length).unwrap_or(SCRIPT).min(SCRIPT)];
    reader.read_at(0, &mut script)?;
    let (Some(total), Some(tail)) = (number_after(&script, TOTAL)?, number_after(&script, TAIL)?)
    else {
        return Ok(None);
    };
    let (Some(start), Some(runtime)) = (length.checked_sub(total), length.checked_sub(tail)) else {
        return Err(invalid(
            NAME,
            format_args!(
                "the script says that {total} bytes follow it, and the whole file has {length}, so a part of it is missing"
            ),
        ));
    };
    let before = usize::try_from(start).ok().and_then(|at| at.checked_sub(1));
    if before.and_then(|at| script.get(at)) != Some(&b'\n') || runtime < start {
        return Err(invalid(NAME, "the lengths in the script do not fit it"));
    }
    Ok(Some(Medium::Unix(Script { start, runtime })))
}

/// The number after `key`. The script can repeat it, but not change it.
fn number_after(script: &[u8], key: &[u8]) -> Result<Option<u64>, ArchiveError> {
    let mut found = None;
    for at in 0..script.len().saturating_sub(key.len()) {
        if !script[at..].starts_with(key) {
            continue;
        }
        let number = script[at + key.len()..]
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .try_fold((0_u64, 0), |(number, digits), byte| {
                let number = number
                    .checked_mul(10)?
                    .checked_add(u64::from(byte - b'0'))?;
                Some((number, digits + 1))
            });
        match (number, found) {
            (Some((_, 0)), _) => {}
            (Some((number, _)), None) => found = Some(number),
            (Some((number, _)), Some(other)) if number == other => {}
            _ => return Err(invalid(NAME, "the script has two lengths for one part")),
        }
    }
    Ok(found)
}

/// How a data file packs its files.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Packing {
    /// A ZIP as it is.
    Zip,
    /// A ZIP in one LZMA stream.
    Lzma {
        /// What the decoder takes.
        memory: u64,
    },
    Unknown,
}

#[derive(Debug)]
struct DataFile {
    name: String,
    at: u64,
    length: u64,
    packing: Packing,
}

/// Where the bytes of a file are.
#[derive(Clone, Copy, Debug)]
pub(super) enum Body {
    /// In the ZIP of a data file, from `data` on.
    Packed { file: usize, data: u64, method: u16 },
    /// In the installer itself, changed with `mask`. The CRC-32 is not
    /// recorded: it was taken while all data after a Windows launcher was
    /// compared with the recorded one.
    Own { mask: u8, crc32: Option<u32> },
    /// A data file that is not read.
    Unread,
}

#[derive(Debug)]
pub(super) struct Install4j {
    unix: bool,
    files: Vec<DataFile>,
    /// Whether the data after a Windows launcher has its CRC-32.
    intact: Option<bool>,
}

/// The bytes of a data file, read forward.
struct Part {
    source: Arc<dyn ReadSource>,
    at: u64,
    end: u64,
    read: u64,
}

impl Read for Part {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let left = usize::try_from(self.end - self.at).unwrap_or(usize::MAX);
        let count = buffer.len().min(left);
        let count = self
            .source
            .read_at(self.at, &mut buffer[..count])
            .map_err(io::Error::other)?;
        self.at += count as u64;
        self.read += count as u64;
        Ok(count)
    }
}

/// An LZMA stream that is read forward, and how far it was decoded.
struct Unpacked {
    decoder: LzmaReader<BufReader<Part>>,
    at: u64,
    /// The bytes of the installer that were already counted.
    counted: u64,
}

impl Unpacked {
    fn new(source: Arc<dyn ReadSource>, at: u64, length: u64) -> Result<Self, ArchiveError> {
        let part = Part {
            source,
            at,
            end: at + length,
            read: 0,
        };
        let input = BufReader::with_capacity(CHUNK, part);
        let mut decoder = LzmaReader::new_mem_limit(input, u32::MAX, None).map_err(lzma)?;
        decoder.set_relaxed_end_condition(false);
        Ok(Self {
            decoder,
            at: 0,
            counted: 0,
        })
    }

    /// The bytes of the installer read since the last call.
    fn taken(&mut self) -> u64 {
        let read = self.decoder.inner().get_ref().read;
        read - std::mem::replace(&mut self.counted, read)
    }
}

impl Read for Unpacked {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.decoder.read(buffer).map_err(|error| {
            // The source reports its own errors through the decoder.
            match error.kind() {
                io::ErrorKind::Other => error,
                _ => io::Error::other(lzma(error)),
            }
        })?;
        self.at += count as u64;
        Ok(count)
    }
}

fn lzma(error: io::Error) -> ArchiveError {
    match error.kind() {
        io::ErrorKind::UnexpectedEof => invalid(NAME, "the LZMA data ends early"),
        io::ErrorKind::OutOfMemory => ArchiveError::LimitExceeded("decoder memory".into()),
        _ => invalid(NAME, "the LZMA data is damaged"),
    }
}

#[derive(Default)]
pub(super) struct State {
    /// The data file that is being decoded.
    unpacked: Option<(usize, Unpacked)>,
}

impl Install4j {
    fn file(&self, body: Body) -> Option<&DataFile> {
        match body {
            Body::Packed { file, .. } => self.files.get(file),
            Body::Own { .. } | Body::Unread => None,
        }
    }
}

impl Kind for Install4j {
    const NAME: &'static str = NAME;
    const FORMAT: &'static str = super::INSTALL4J;
    type Body = Body;
    type State = State;

    fn work(&self, member: &Member<Body>) -> Work {
        match (member.body, self.file(member.body).map(|file| file.packing)) {
            (Body::Packed { data, .. }, Some(Packing::Lzma { memory })) => Work {
                memory,
                before: data,
            },
            _ => Work::default(),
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
        let (number, data, method) = match member.body {
            Body::Packed { file, data, method } => (file, data, method),
            Body::Own { mask, crc32 } => {
                if setup.kind.intact == Some(false) {
                    return Err(invalid(
                        NAME,
                        "the CRC-32 of its data does not match, and this file has none of its own",
                    ));
                }
                reader.seek(SeekFrom::Start(member.at))?;
                let mut input = Masked {
                    input: reader.take(member.packed),
                    mask,
                };
                output.copy(&mut input)?;
                if crc32.is_some_and(|crc32| crc32 != output.crc.clone().finalize()) {
                    return Err(ArchiveError::SourceChanged);
                }
                return Ok(());
            }
            Body::Unread => return Err(invalid(NAME, "a data file is not readable")),
        };
        let file = &setup.kind.files[number];
        if file.packing == Packing::Zip {
            reader.seek(SeekFrom::Start(file.at + data))?;
            return zipped::decode(reader, method, member.packed, output);
        }
        // Go on from the file before, or start again.
        let mut unpacked = match state.unpacked.take() {
            Some((open, unpacked)) if open == number && unpacked.at <= data => unpacked,
            _ => {
                let source = reader.source().map(Arc::clone).ok_or_else(|| {
                    ArchiveError::Unsupported("the installer is not read from a source".into())
                })?;
                Unpacked::new(source, file.at, file.length)?
            }
        };
        let mut chunk = vec![0; CHUNK];
        while unpacked.at < data {
            let count = usize::try_from(data - unpacked.at)
                .unwrap_or(CHUNK)
                .min(CHUNK);
            let count = unpacked.read(&mut chunk[..count])?;
            if count == 0 {
                return Err(invalid(NAME, "the LZMA data ends early"));
            }
            reader.account_archive_reads(unpacked.taken())?;
            output.pass(count as u64)?;
        }
        zipped::decode(&mut unpacked, method, member.packed, output)?;
        reader.account_archive_reads(unpacked.taken())?;
        state.unpacked = Some((number, unpacked));
        Ok(())
    }

    /// Folders are recorded as `bin\/`. A file name keeps a backslash, which
    /// Unix allows in it. The launcher's own files have Windows names.
    fn path(&self, member: &Member<Body>, name: &mut NameResolution) {
        if member.directory || member.own {
            name.separate_backslashes();
        }
    }

    fn checked(&self, member: &Member<Body>) -> bool {
        member.crc32.is_some() || matches!(member.body, Body::Own { crc32: Some(_), .. })
    }

    fn details(&self, member: Option<&Member<Body>>) -> Vec<FormatDetail> {
        match member {
            None => {
                let system = if self.unix { "Unix" } else { "Windows" };
                let names: Vec<_> = self
                    .files
                    .iter()
                    .map(|file| {
                        let packing = match file.packing {
                            Packing::Zip => "ZIP",
                            Packing::Lzma { .. } => "LZMA",
                            Packing::Unknown => "not known",
                        };
                        format!("{} ({packing})", file.name)
                    })
                    .collect();
                vec![
                    FormatDetail::new("System", system.to_owned()),
                    FormatDetail::new("Data files", names.join(", ")),
                ]
            }
            Some(member) => self
                .file(member.body)
                .map(|file| FormatDetail::new("Data file", file.name.clone()))
                .into_iter()
                .collect(),
        }
    }

    fn checks(&self) -> Vec<String> {
        vec![
            match self.intact {
                Some(true) => {
                    "All data after the launcher matched its CRC-32 when the installer was opened."
                }
                Some(false) => "The data after the launcher does not match its CRC-32.",
                None => "The script has no checksum for the data after it.",
            }
            .into(),
            if self.unix {
                "Each installed file has a CRC-32, which is compared when the file is read. The runtime archive has none."
            } else {
                "Each installed file has a CRC-32, which is compared when the file is read. The launcher's own files are checked with all data."
            }
            .into(),
        ]
    }

    fn unlisted(&self) -> String {
        if self.unix {
            "the script of the installer is not listed"
        } else {
            "the launcher and its settings are not listed"
        }
        .into()
    }
}

/// Bytes that a launcher changed with one value.
struct Masked<R> {
    input: R,
    mask: u8,
}

impl<R: Read> Read for Masked<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.input.read(buffer)?;
        for byte in &mut buffer[..count] {
            *byte ^= self.mask;
        }
        Ok(count)
    }
}

/// Read all of `at..end` and compare it with `crc32`. The files of the
/// launcher, which are in it one after another, get a CRC-32 of their own.
fn intact(
    opening: &Opening<'_>,
    reader: &mut BudgetReader,
    (at, end): (u64, u64),
    crc32: u32,
    own: &mut [Member<Body>],
) -> Result<bool, ArchiveError> {
    let mut whole = crc32fast::Hasher::new();
    let mut parts: Vec<_> = own
        .iter()
        .map(|file| (file.at, file.at + file.size, crc32fast::Hasher::new()))
        .collect();
    let mut next = 0;
    let mut chunk = vec![0; CHUNK];
    reader.seek(SeekFrom::Start(at))?;
    let mut input = reader.take(end - at);
    let mut done = at;
    loop {
        let count = input.read(&mut chunk)?;
        if count == 0 {
            break;
        }
        let bytes = &mut chunk[..count];
        whole.update(bytes);
        let after = done + count as u64;
        if parts.get(next).is_some_and(|part| part.0 < after) {
            bytes.iter_mut().for_each(|byte| *byte ^= MASK);
        }
        // The files follow one another, so none is looked at twice.
        while let Some((from, until, hasher)) = parts.get_mut(next).filter(|part| part.0 < after) {
            let from = (*from).max(done) - done;
            let to = (*until).min(after) - done;
            hasher.update(&bytes[from as usize..to as usize]);
            if *until > after {
                break;
            }
            next += 1;
        }
        done = after;
        opening.report(done - at, end - at);
    }
    for (file, (_, _, hasher)) in own.iter_mut().zip(parts) {
        if let Body::Own { crc32, .. } = &mut file.body {
            *crc32 = Some(hasher.finalize());
        }
    }
    Ok(done == end && whole.finalize() == crc32)
}

/// A file that the launcher keeps for itself.
fn own(name: &[u8], at: u64, size: u64, body: Body) -> Member<Body> {
    Member {
        name: name.to_vec(),
        utf8: false,
        own: true,
        directory: false,
        encrypted: false,
        size,
        packed: size,
        at,
        crc32: None,
        codec: Some(STORED.into()),
        written: Written::Unknown,
        refusal: None,
        body,
    }
}

/// The fields of a Windows launcher before its data files: two tables of
/// texts, then its own files. Only the names of the files are kept, as one
/// of the other texts is a license key.
fn launcher_files(fields: &mut Fields<'_>) -> Result<Vec<Member<Body>>, ArchiveError> {
    let count = |count: u32| {
        if count > MAX_STRINGS {
            return Err(invalid(NAME, "its launcher has too many texts"));
        }
        Ok(count)
    };
    let mut names = Vec::new();
    for _ in 0..count(fields.u32()?)? {
        let (key, length) = (fields.u32()?, fields.u32()?);
        if key == NAMES {
            names = fields.bytes(length.into(), MAX_NAMES)?;
        } else {
            fields.skip(length.into())?;
        }
    }
    for _ in 0..count(fields.u32()?)? {
        fields.u32()?;
        let length = fields.u32()?;
        fields.skip(length.into())?;
    }
    if fields.u32()? != 0 {
        return Err(invalid(NAME, "the texts of its launcher do not end"));
    }
    let mut members = Vec::new();
    for name in names.split(|&byte| byte == b';') {
        if name.is_empty() {
            continue;
        }
        let size = fields.u64()?;
        let body = Body::Own {
            mask: MASK,
            crc32: None,
        };
        members.push(own(name, fields.at, size, body));
        fields.skip(size)?;
    }
    Ok(members)
}

/// The list of the data files, which are after it in the same order.
fn data_files(fields: &mut Fields<'_>) -> Result<Vec<DataFile>, ArchiveError> {
    if u32::from_be_bytes(fields.array()?) != TABLE {
        return Err(invalid(NAME, "its list of data files is missing"));
    }
    let count = u32::from_be_bytes(fields.array()?);
    if count > MAX_DATA_FILES {
        return Err(invalid(NAME, "it has too many data files"));
    }
    let mut files = Vec::new();
    for _ in 0..count {
        let name = u16::from_be_bytes(fields.array()?);
        let name = fields.bytes(name.into(), usize::from(u16::MAX))?;
        let name: String = String::from_utf8_lossy(&name)
            .chars()
            .map(|letter| {
                if letter.is_control() {
                    '\u{fffd}'
                } else {
                    letter
                }
            })
            .collect();
        files.push(DataFile {
            name,
            at: 0,
            length: u64::from_be_bytes(fields.array()?),
            packing: Packing::Unknown,
        });
    }
    for file in &mut files {
        file.at = fields.at;
        fields.skip(file.length)?;
    }
    Ok(files)
}

/// What the entries of all data files may still take.
struct Left {
    entries: u64,
    metadata: u64,
}

/// List the files that one data file packs.
fn list(
    opening: &Opening<'_>,
    reader: &mut BudgetReader,
    file: &mut DataFile,
    left: &mut Left,
    done: u64,
) -> Result<Option<Vec<embedded::EmbeddedFile>>, ArchiveError> {
    let mut head = [0; 13];
    let count = usize::try_from(file.length).unwrap_or(13).min(13);
    reader.read_at(file.at, &mut head[..count])?;
    let limits = ArchiveLimits {
        max_entries: left.entries,
        max_metadata_bytes: left.metadata,
        max_read_bytes: opening
            .limits
            .max_read_bytes
            .saturating_sub(reader.bytes_read()),
        operation_timeout: reader.remaining_time(),
        ..opening.limits.clone()
    };
    if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
        file.packing = Packing::Zip;
        let slice = SourceSlice::new(Arc::clone(&opening.source), file.at, file.length)?;
        let meter = Some(opening.meter.clone());
        let mut part = BudgetReader::over_source(Arc::new(slice), meter, &limits, opening.cancel);
        let files = embedded::list(&mut part, false, &limits)?;
        reader.account_archive_reads(part.bytes_read())?;
        return Ok(Some(files));
    }
    // The properties of all known media, and a dictionary.
    if count < 13 || head[0] != 0x5d || head[1] != 0 {
        return Ok(None);
    }
    let dictionary = u32::from_le_bytes([head[1], head[2], head[3], head[4]]);
    let size = u64::from_le_bytes(head[5..].try_into().expect("eight bytes"));
    let memory = |window: u64| lzma_memory(window.max(4096), lzma_lc_lp(head[0]));
    let window = u64::from(dictionary);
    opening
        .limits
        .decoder_memory
        .check(memory(window.min(grown(size))))?;
    let mut unpacked = Unpacked::new(Arc::clone(&opening.source), file.at, file.length)?;
    let mut counted = 0;
    let part = Counted {
        input: &mut unpacked,
        meter: opening.meter,
        total: &mut counted,
        limit: limits.max_read_bytes,
    };
    let mut input = BufReader::with_capacity(CHUNK, part);
    let mut end = 0;
    let files = embedded::walk(&mut input, &limits, &mut |at| {
        end = at;
        reader.check()?;
        opening.progress.report(
            crate::archive::OpenProgress::bytes(
                crate::archive::OpenPhase::Reading,
                done,
                Some(opening.source.len()),
            )
            .decoded(at, (size != u64::MAX).then_some(size)),
        );
        Ok(())
    })?;
    drop(input);
    reader.account_archive_reads(counted)?;
    file.packing = Packing::Lzma {
        memory: memory(window.min(grown(end))),
    };
    Ok(Some(files))
}

/// The most that the window of a decoder grows to for `size` bytes.
fn grown(size: u64) -> u64 {
    size.saturating_add(CHUNK as u64)
        .checked_next_power_of_two()
        .unwrap_or(u64::MAX)
}

/// Counts what the decoder reads from the installer while it is listed.
struct Counted<'a> {
    input: &'a mut Unpacked,
    meter: &'a crate::archive::source::ReadMeter,
    total: &'a mut u64,
    limit: u64,
}

impl Read for Counted<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.input.read(buffer)?;
        let taken = self.input.taken();
        self.meter.add(taken);
        *self.total += taken;
        if *self.total > self.limit {
            return Err(io::Error::other(ArchiveError::LimitExceeded(
                "actual archive bytes read".into(),
            )));
        }
        Ok(count)
    }
}

pub(super) fn open(
    opening: Opening<'_>,
    mut reader: BudgetReader,
    medium: Medium,
) -> Result<OpenedArchive, ArchiveError> {
    let start = medium.start();
    let mut warnings = Vec::new();
    let mut kind = Install4j {
        unix: matches!(medium, Medium::Unix(_)),
        files: Vec::new(),
        intact: None,
    };
    let mut members;
    match medium {
        Medium::Windows { start, end } => {
            let mut fields = Fields::new(&mut reader, start + 8, end, "install4j installer")?;
            let (crc32, length) = (fields.u32()?, fields.u64()?);
            let data = fields.at;
            let after = data
                .checked_add(length)
                .filter(|&after| after <= end)
                .ok_or_else(|| {
                    invalid(
                        NAME,
                        format_args!(
                            "it has {length} bytes of data after byte {data} and the file ends at byte {end}, so a part of it is missing"
                        ),
                    )
                })?;
            fields.end = after;
            members = launcher_files(&mut fields)?;
            kind.files = data_files(&mut fields)?;
            if fields.at != after {
                return Err(invalid(NAME, "its data files do not fill its data"));
            }
            drop(fields);
            let intact = intact(&opening, &mut reader, (data, after), crc32, &mut members)?;
            kind.intact = Some(intact);
            if !intact {
                warnings.push(
                    "The CRC-32 of the installer's data does not match, so the file is damaged. Each installed file has a CRC-32 of its own.".into(),
                );
            }
        }
        Medium::Unix(script) => {
            let mut fields = Fields::new(
                &mut reader,
                script.start,
                script.runtime,
                "install4j installer",
            )?;
            kind.files = data_files(&mut fields)?;
            if fields.at != script.runtime {
                return Err(invalid(
                    NAME,
                    "its data files do not end where the runtime archive starts",
                ));
            }
            drop(fields);
            members = vec![own(
                RUNTIME,
                script.runtime,
                reader.len() - script.runtime,
                Body::Own {
                    mask: 0,
                    crc32: None,
                },
            )];
        }
    }
    let mut left = Left {
        entries: opening
            .limits
            .max_entries
            .saturating_sub(members.len() as u64),
        metadata: opening.limits.max_metadata_bytes,
    };
    let mut folders = std::collections::HashSet::new();
    let mut installed = Vec::new();
    for (number, file) in kind.files.iter_mut().enumerate() {
        let done = file.at;
        let Some(files) = list(&opening, &mut reader, file, &mut left, done)? else {
            let mut unread = own(file.name.as_bytes(), file.at, file.length, Body::Unread);
            unread.utf8 = true;
            unread.codec = None;
            unread.refusal = Some(
                "the data file is neither a ZIP nor LZMA data. The installer may have a password, which ArcForge does not support".into(),
            );
            members.push(unread);
            continue;
        };
        left.entries = left.entries.saturating_sub(files.len() as u64);
        for packed in files {
            left.metadata = left
                .metadata
                .checked_sub(size_of::<Member<Body>>() as u64 + packed.name.len() as u64)
                .ok_or_else(|| ArchiveError::LimitExceeded("installer metadata bytes".into()))?;
            // Each data file repeats the folders that it needs.
            if packed.is_directory() && !folders.insert(packed.name.clone()) {
                continue;
            }
            let body = Body::Packed {
                file: number,
                data: packed.data,
                method: packed.method,
            };
            let solid = matches!(file.packing, Packing::Lzma { .. });
            let mut member = zipped::member(packed, if solid { 0 } else { file.at }, body);
            if solid && member.codec.as_deref() == Some(STORED) {
                member.codec = Some(LZMA.into());
            }
            if member.name.ends_with(b".jar.pack") {
                member.refusal = Some(
                    "the Java archive is packed with pack200, which ArcForge does not unpack"
                        .into(),
                );
            }
            installed.push(member);
        }
    }
    installed.append(&mut members);
    let opened_read = reader.bytes_read();
    opening.finish(
        Setup {
            kind,
            start,
            members: installed,
            warnings,
        },
        opened_read,
    )
}
