//! Wise installers whose files are ZIP entries. A header after the program
//! gives the members in front of the installed files, and one of them, the
//! compiled script, says where the files go. The script is searched for the
//! records of files that the ZIP has, and is not run. The layout is by
//! observation of the Python 1.5.2 to 2.3.5 installers; see
//! `docs/research/installers.md`.

use std::collections::{HashMap, HashSet};
use std::io::{Seek, SeekFrom};
use std::sync::Arc;

use super::{
    Checked, Fields, Kind, Member, Opening, Setup, Work, invalid, rename, unsupported, zipped,
};
use crate::archive::members::Decoded;
use crate::archive::program::Span;
use crate::archive::provider::BudgetReader;
use crate::archive::provider::embedded::{self, EmbeddedFile};
use crate::archive::registry::OpenedArchive;
use crate::archive::source::SourceSlice;
use crate::archive::{ArchiveError, FormatDetail, NameResolution};

const NAME: &str = "Wise";
/// Ten sizes in the oldest known header, fourteen later.
const MAX_LENGTHS: usize = 13;
/// The values between the sizes and the marker of the texts.
const MAX_VALUES: usize = 24;
/// Longer than any path of Windows.
const MAX_PATH: usize = 512;
/// A Windows program ends at a multiple of its unit. Wise starts inside the
/// last one.
const MAX_BACK: u64 = 512;

/// The header after the program.
pub(super) struct Header {
    pub start: u64,
    /// The signature of the program, or the end of the file.
    end: u64,
    script_size: u64,
    /// `None` when the files are not ZIP entries.
    front: Option<Front>,
}

/// The members in front of the installed files.
struct Front {
    /// Their lengths, in their order. Some are not used.
    lengths: Vec<u64>,
    /// Where the first one starts.
    at: u64,
}

/// The header after the program. A few bytes from its start, the same sizes
/// can look like another header, so the one that leads to a script is taken.
pub(super) fn header(
    reader: &mut BudgetReader,
    span: Span,
) -> Result<Option<Header>, ArchiveError> {
    let back = (span.unit.min(MAX_BACK) - 1).min(span.start);
    let mut first = None;
    for start in (span.start - back..=span.start).rev() {
        let Some(header) = parse(reader, start, span.end)? else {
            continue;
        };
        if let Some(front) = &header.front
            && let Some((files, _)) = or_none(front.files(reader, span.end))?
            && files.iter().any(|file| file.size == header.script_size)
        {
            return Ok(Some(header));
        }
        first.get_or_insert(header);
    }
    Ok(first)
}

impl Front {
    /// The files, and where the one after them starts.
    fn files(
        &self,
        reader: &mut BudgetReader,
        end: u64,
    ) -> Result<(Vec<EmbeddedFile>, u64), ArchiveError> {
        let mut at = self.at;
        let mut files = Vec::new();
        for &length in &self.lengths {
            let Some(file) = embedded::local(reader, at, end)? else {
                break;
            };
            // A size that is not used has another value.
            if file.end() - file.header == length {
                at = file.end();
                files.push(file);
            }
        }
        Ok((files, at))
    }
}

/// A field that is not there means that this is no header, and an error of
/// the file is still one.
fn or_none<T>(result: Result<T, ArchiveError>) -> Result<Option<T>, ArchiveError> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(ArchiveError::InvalidArchive(_)) => Ok(None),
        Err(error) => Err(error),
    }
}

/// The header at `start`. The length of the file, which is its last size,
/// tells it from other data.
fn parse(reader: &mut BudgetReader, start: u64, end: u64) -> Result<Option<Header>, ArchiveError> {
    let mut fields = Fields::new(reader, start, end, "Wise installer")?;
    // The length of the name of a DLL, which no known installer has, and
    // values that are not known.
    let Some(script_size) = or_none((|| {
        if fields.u8()? != 0 {
            return Err(invalid(NAME, "it has a DLL name"));
        }
        fields.skip(24)?;
        fields.u32()
    })())?
    else {
        return Ok(None);
    };
    let mut lengths = Vec::new();
    loop {
        match or_none(fields.u32())?.map(u64::from) {
            Some(length) if length == end => break,
            Some(length) if lengths.len() < MAX_LENGTHS => lengths.push(length),
            _ => return Ok(None),
        }
    }
    // The unpacked size of the last member.
    if script_size == 0 || lengths.pop().is_none() {
        return Ok(None);
    }
    Ok(Some(Header {
        start,
        end,
        script_size: script_size.into(),
        front: or_none(front(fields, lengths))?,
    }))
}

/// Later versions put a bitmap first, then values, a marker and the texts of
/// the first window.
fn front(mut fields: Fields<'_>, mut lengths: Vec<u64>) -> Result<Front, ArchiveError> {
    let mut pair = fields.array::<2>()?;
    if pair != *b"PK" {
        let more = fields.array::<2>()?;
        let bitmap = u32::from_le_bytes([pair[0], pair[1], more[0], more[1]]);
        lengths.insert(0, bitmap.into());
        fields.u32()?;
        let mut values = 0;
        loop {
            pair = fields.array()?;
            if matches!(u16::from_le_bytes(pair), 0x0008 | 0x0800) {
                break;
            }
            values += 1;
            if values > MAX_VALUES {
                return Err(invalid(NAME, "its header does not end"));
            }
            fields.skip(2)?;
        }
        let text = fields.u8()?;
        fields.skip(text.into())?;
        pair = fields.array()?;
    }
    if pair != *b"PK" || fields.array()? != *b"\x03\x04" {
        return Err(invalid(NAME, "its files are not ZIP entries"));
    }
    Ok(Front {
        lengths,
        at: fields.at - 4,
    })
}

/// Where the data of a file is.
#[derive(Clone, Copy, Debug)]
pub(super) struct Body {
    data: u64,
    method: u16,
}

#[derive(Debug)]
pub(super) struct Wise {
    /// How many files the script gives a path.
    named: usize,
    installed: usize,
}

impl Kind for Wise {
    const NAME: &'static str = NAME;
    const FORMAT: &'static str = super::WISE;
    type Body = Body;
    type State = ();

    fn work(&self, _member: &Member<Body>) -> Work {
        Work::default()
    }

    fn decode(
        setup: &Setup<Self>,
        index: usize,
        (): &mut (),
        reader: &mut BudgetReader,
        output: &mut Checked<'_>,
    ) -> Result<(), ArchiveError> {
        let member = &setup.members[index];
        reader.seek(SeekFrom::Start(member.body.data))?;
        zipped::decode(reader, member.body.method, member.packed, output)
    }

    /// `%MAINDIR%\lines.txt` is `MAINDIR/lines.txt`: a folder that the
    /// installer chooses when it runs keeps its name.
    fn path(&self, _member: &Member<Body>, name: &mut NameResolution) {
        name.separate_backslashes();
        rename(name, variables);
    }

    fn details(&self, member: Option<&Member<Body>>) -> Vec<FormatDetail> {
        match member {
            None => vec![FormatDetail::new(
                "Paths",
                format!(
                    "The script gives the paths of {} of the {} files.",
                    self.named, self.installed
                ),
            )],
            Some(member) if member.own => vec![FormatDetail::new(
                "Path",
                "The script does not give one that ArcForge can read.".to_owned(),
            )],
            Some(member) if member.name.is_ascii() => vec![FormatDetail::new(
                "Path in the script",
                String::from_utf8_lossy(&member.name).into_owned(),
            )],
            Some(_) => Vec::new(),
        }
    }

    fn checks(&self) -> Vec<String> {
        vec!["Each file has a CRC-32, which is compared when the file is read.".into()]
    }

    fn unlisted(&self) -> String {
        "the program of the installer is not listed".into()
    }
}

/// Take the signs from each `%NAME%`. Another one is a part of the name.
fn variables(path: &str) -> String {
    let mut text = String::with_capacity(path.len());
    let mut rest = path;
    while let Some(at) = rest.find('%') {
        let (before, after) = (&rest[..at], &rest[at + 1..]);
        text.push_str(before);
        let name = after.find('%').map(|end| &after[..end]).filter(|name| {
            !name.is_empty()
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        });
        match name {
            Some(name) => {
                text.push_str(name);
                rest = &after[name.len() + 1..];
            }
            None => {
                text.push('%');
                rest = after;
            }
        }
    }
    text.push_str(rest);
    text
}

/// Keeps the script in memory.
struct Script {
    bytes: Vec<u8>,
}

impl Decoded for Script {
    fn pass(&mut self, _count: u64) -> Result<(), ArchiveError> {
        Ok(())
    }

    fn take(&mut self, bytes: &[u8]) -> Result<(), ArchiveError> {
        self.bytes
            .try_reserve(bytes.len())
            .map_err(|_| ArchiveError::LimitExceeded("installer script memory".into()))?;
        self.bytes.extend_from_slice(bytes);
        Ok(())
    }
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// The path that the script gives each of `files`. Their records count from
/// `base`. A record has the start, the end, the date, the time and the size
/// of an entry, and all of them have to agree. The CRC-32 after them is not
/// compared: some installers have another one there.
fn paths(script: &[u8], files: &[EmbeddedFile], base: u64) -> HashMap<usize, Vec<u8>> {
    let mut starts = HashMap::with_capacity(files.len());
    for (index, file) in files.iter().enumerate() {
        if let Some(start) = file
            .header
            .checked_sub(base)
            .and_then(|start| u32::try_from(start).ok())
        {
            starts.insert(start, index);
        }
    }
    let mut paths = HashMap::new();
    for at in 0..script.len().saturating_sub(16) {
        let Some(&index) = starts.get(&u32_at(script, at)) else {
            continue;
        };
        let file = &files[index];
        let same = u64::from(u32_at(script, at + 4)) == file.end() - base
            && script[at + 8..at + 10] == file.date.to_le_bytes()
            && script[at + 10..at + 12] == file.time.to_le_bytes()
            && u64::from(u32_at(script, at + 12)) == file.size;
        if !same {
            continue;
        }
        // Twenty zero bytes and a CRC-32, except in the oldest scripts.
        let mut text = &script[at + 16..];
        if text.len() > 24 && text[..20].iter().all(|&byte| byte == 0) {
            text = &text[24..];
        }
        let end = text.iter().take(MAX_PATH).position(|&byte| byte == 0);
        if let Some(path) = end.map(|end| &text[..end])
            && path.first() == Some(&b'%')
        {
            paths.entry(index).or_insert_with(|| path.to_vec());
        }
    }
    paths
}

pub(super) fn open(
    opening: Opening<'_>,
    mut reader: BudgetReader,
    header: Header,
) -> Result<OpenedArchive, ArchiveError> {
    let Some(front) = header.front else {
        return Err(unsupported(
            NAME,
            "the files are Deflate data without ZIP records, as older versions of Wise wrote them. ArcForge reads installers with ZIP records",
        ));
    };
    // The offsets of the directory count from the start of the program.
    let slice = SourceSlice::new(Arc::clone(&opening.source), 0, header.end)?;
    let meter = Some(opening.meter.clone());
    let mut part =
        BudgetReader::over_source(Arc::new(slice), meter, opening.limits, opening.cancel);
    let mut files = embedded::list(&mut part, true, opening.limits)?;
    files.sort_unstable_by_key(|file| file.header);
    let listed: HashSet<u64> = files.iter().map(|file| file.header).collect();
    let (front, base) = front.files(&mut part, header.end)?;
    let script = front
        .iter()
        .find(|file| file.size == header.script_size)
        .cloned();
    // Some files in front are not in the directory.
    let hidden: Vec<_> = front
        .into_iter()
        .filter(|file| !listed.contains(&file.header))
        .collect();
    let runs_into_another = |file: &EmbeddedFile| {
        let next = files.partition_point(|other| other.header < file.header);
        files
            .get(next)
            .is_some_and(|other| other.header < file.end())
    };
    if hidden.iter().any(runs_into_another) {
        return Err(invalid(NAME, "its files run into one another"));
    }
    let Some(script) = script else {
        return Err(invalid(NAME, "it has no script where its header puts it"));
    };
    if script.size > opening.limits.max_metadata_bytes {
        return Err(ArchiveError::LimitExceeded("installer script bytes".into()));
    }
    opening.limits.decoder_memory.check(script.size)?;
    let mut text = Script { bytes: Vec::new() };
    let mut checked = Checked {
        output: &mut text,
        crc: crc32fast::Hasher::new(),
        left: script.size,
        name: NAME,
    };
    part.seek(SeekFrom::Start(script.data))?;
    zipped::decode(&mut part, script.method, script.packed, &mut checked)?;
    checked.finish(Some(script.crc32))?;
    opening.report(part.bytes_read(), header.end);
    reader.account_archive_reads(part.bytes_read())?;
    let mut paths = paths(&text.bytes, &files, base);
    let kind = Wise {
        named: paths.len(),
        installed: files.len() + hidden.len(),
    };
    let member = |file: EmbeddedFile, path: Option<Vec<u8>>| {
        let body = Body {
            data: file.data,
            method: file.method,
        };
        let mut member = zipped::member(file, 0, body);
        match path {
            Some(path) => {
                member.name = path;
                member.utf8 = false;
                member.directory = false;
            }
            None => member.own = true,
        }
        member
    };
    let mut members = Vec::with_capacity(files.len() + hidden.len());
    let mut own = Vec::new();
    for (index, file) in files.into_iter().enumerate() {
        let path = paths.remove(&index);
        let list = if path.is_some() {
            &mut members
        } else {
            &mut own
        };
        list.push(member(file, path));
    }
    members.append(&mut own);
    for (number, mut file) in (1..).zip(hidden) {
        if file.name.is_empty() {
            file.name = if file.header == script.header {
                b"script.bin".to_vec()
            } else {
                format!("data-{number}.bin").into_bytes()
            };
        }
        members.push(member(file, None));
    }
    let opened_read = reader.bytes_read();
    opening.finish(
        Setup {
            kind,
            start: header.start,
            members,
            warnings: Vec::new(),
        },
        opened_read,
    )
}
