//! Parse raw LHA paths without the decoder's filesystem path sanitizer.
//! Unsafe names and duplicate records must reach the shared placement policy.

use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::sync::{Arc, OnceLock};

use delharc::CompressionMethod;
use delharc::error::{LhaError, LhaHeaderError};
use delharc::header::{LhaHeader, OsType, TimestampResult};
use sha2::{Digest, Sha256};

use super::{Codec, Comment, Item, Member, Session, invalid, stream};
use crate::archive::provider::BudgetReader;
use crate::archive::registry::{ArchiveContents, OpenedArchive};
use crate::archive::self_extracting;
use crate::archive::source::{ReadMeter, ReadSource};
use crate::archive::tar::part;
use crate::archive::views::mac::{self, macbinary};
use crate::archive::{
    ArchiveEntry, ArchiveError, ArchiveLimits, CancellationToken, ChecksumAlgorithm, EntryChecksum,
    EntryFacts, EntryId, EntryKind, EntryLink, FilenameChoice, FilenameEncoding, FilenamePolicy,
    FormatDetail, ModifiedTime, NameProvenance, NameResolution, NameState, OpenPhase, OpenProgress,
    OpenProgressSink, apple_double,
};

/// The system byte of a header that a Mac program wrote.
const MAC: u8 = b'm';

/// The most bytes that one header can have. Its extended headers form a chain
/// without an end of its own.
const MAX_HEADER: u64 = 16 * 1024 * 1024;

/// Extended headers form a chain. Bound and hash it as it is read, before
/// the decoder can accumulate an arbitrary number of extensions.
struct HeaderReader<'a> {
    /// A header is read in many small parts.
    input: BufReader<&'a mut BudgetReader>,
    hash: &'a mut Sha256,
    left: u64,
}

impl Read for HeaderReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.left == 0 && !buf.is_empty() {
            return Err(io::Error::other(ArchiveError::LimitExceeded(
                "LHA header bytes".into(),
            )));
        }
        let len = (buf.len() as u64).min(self.left) as usize;
        let n = self.input.read(&mut buf[..len])?;
        self.hash.update(&buf[..n]);
        self.left -= n as u64;
        Ok(n)
    }
}

/// What is at the place where a header should be.
enum Next {
    Member {
        header: LhaHeader,
        /// Where its data starts.
        data: u64,
    },
    End,
    /// What is wrong with the header, to go after "the header".
    Damaged(&'static str),
}

/// Read the header at `at`, which can have `left` bytes for the limit on all
/// headers.
fn read_header(
    reader: &mut BudgetReader,
    hash: &mut Sha256,
    at: u64,
    left: u64,
) -> Result<Next, ArchiveError> {
    reader.seek(SeekFrom::Start(at))?;
    let most = left.min(MAX_HEADER);
    let mut input = HeaderReader {
        input: BufReader::with_capacity(512, reader),
        hash,
        left: most,
    };
    let header = LhaHeader::read(&mut input);
    let length = most - input.left;
    let error = match header {
        Ok(Some(header)) => {
            return Ok(Next::Member {
                header,
                data: at + length,
            });
        }
        Ok(None) => return Ok(Next::End),
        Err(error) => error,
    };
    Ok(Next::Damaged(match error {
        LhaError::Io(error) => match ArchiveError::from(error) {
            ArchiveError::InvalidArchive(_) => "goes on past the end of the archive",
            ArchiveError::LimitExceeded(_) if length == MAX_HEADER && left > most => {
                "is larger than 16 MiB"
            }
            other => return Err(other),
        },
        LhaError::HeaderParse(LhaHeaderError::OutOfMemory) => {
            return Err(ArchiveError::LimitExceeded("LHA header memory".into()));
        }
        LhaError::HeaderParse(
            LhaHeaderError::WrappingSumMismatch | LhaHeaderError::Crc16Mismatch,
        ) => "does not match its checksum",
        LhaError::HeaderParse(LhaHeaderError::UnknownLevel) => "has a level that is not known",
        _ => "has sizes that contradict each other",
    }))
}

/// Open the archive in `source`, which starts at `start` in its file. Only
/// the headers are read, and the first bytes of a file that MacLHA may have
/// packed. A file is decoded and checked when it is read.
pub(super) fn open(
    source: Arc<dyn ReadSource>,
    start: u64,
    meter: &ReadMeter,
    policy: &FilenamePolicy,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    progress: &OpenProgressSink,
) -> Result<OpenedArchive, ArchiveError> {
    cancel.check()?;
    source.check_unchanged()?;
    let mut reader =
        BudgetReader::over_source(Arc::clone(&source), Some(meter.clone()), limits, cancel);
    let mut entries = Vec::new();
    let mut members = Vec::new();
    let mut items = Vec::new();
    let mut levels = std::collections::BTreeSet::new();
    let mut methods = std::collections::BTreeSet::new();
    let mut unnamed = Unnamed::default();
    let mut size = 0u64;
    let mut header_bytes = 0u64;
    let mut damage = None;
    let mut hash = Sha256::new();
    hash.update(b"ArcForge LHA v1");
    hash.update(source.len().to_le_bytes());
    let mut offset = 0;
    while offset < reader.len() {
        reader.check()?;
        let left = limits.max_metadata_bytes - header_bytes;
        let next = read_header(&mut reader, &mut hash, offset, left)?;
        let (header, data, codec) = match next {
            Next::End => {
                damage = more_files(&mut reader, offset)?.map(|at| {
                    format!("the header at byte {offset} has a size of zero, which ends an archive, but more files follow from byte {at} on, and they are not listed")
                });
                break;
            }
            Next::Member { header, data } => match Codec::new(&header.compression) {
                Some(codec) => (header, data, codec),
                None => {
                    damage = damaged_header(&mut reader, offset, "names no method")?;
                    break;
                }
            },
            Next::Damaged(problem) => {
                damage = damaged_header(&mut reader, offset, problem)?;
                break;
            }
        };
        header_bytes += data - offset;
        let raw = raw_path(&header);
        let end = data.checked_add(header.compressed_size);
        let Some(end) = end.filter(|&end| end <= reader.len()) else {
            damage = Some(format!(
                "the data of “{}” at byte {data} goes on past the end of the archive, and nothing from there on is listed",
                String::from_utf8_lossy(&raw.path).escape_debug()
            ));
            break;
        };
        let mut member = Member {
            start: data,
            method: header.compression,
            codec,
            packed: header.compressed_size,
            size: header.original_size,
            crc: header.file_crc,
            level: header.level,
            mode: header.parse_unix_permissions().map(|p| u32::from(p.bits())),
            owner: header.parse_unix_uid_gid(),
            problem: None,
            settled: OnceLock::new(),
        };
        if header.is_directory() && member.size == 0 {
            // Amiga programs store a folder as an empty file without a name.
            member.codec = Codec::Nothing;
        }
        if codec == Codec::Known(CompressionMethod::Lh7)
            && header.level == 1
            && header.os_type == b' '
        {
            // The mark of LHARK, which other programs may write too.
            member.codec = Codec::Lhark;
        }
        member.problem = contradiction(&member);
        levels.insert(member.level);
        if member.codec != Codec::Nothing {
            methods.insert(shown_method(&member));
        }
        let mac = mac_file(&mut reader, &header, &member, &raw, (limits, meter))?;
        let id = entries.len() as EntryId;
        let mut found = vec![entry(
            &header,
            raw,
            &mut member,
            offset,
            policy,
            id,
            mac.as_ref(),
        )];
        if !unnamed.settle(&mut found[0].0) {
            found.clear();
        } else if let Some(mac) = &mac
            && let Some(sidecar) = split(&mut found[0], mac)?
        {
            found.push(sidecar);
        }
        for (mut entry, mut item) in found {
            entry.id = entries.len() as EntryId;
            if entry.id >= limits.max_entries {
                return Err(ArchiveError::LimitExceeded("LHA entry count".into()));
            }
            item.member = members.len();
            size = size
                .checked_add(item.len())
                .ok_or_else(|| invalid("decoded size overflow"))?;
            entries.push(entry);
            items.push(item);
        }
        offset = end;
        members.push(member);
        progress.report(OpenProgress::bytes(
            OpenPhase::Reading,
            end,
            Some(source.len()),
        ));
    }
    reader.check()?;
    source.check_unchanged()?;
    if members.is_empty() {
        return Err(invalid(
            damage.unwrap_or_else(|| "missing member header".into()),
        ));
    }
    let contents = ArchiveContents {
        entries,
        compressed_size: source.len(),
        uncompressed_size: size,
        comment_hex: String::new(),
        warnings: damage
            .iter()
            .map(|damage| format!("The archive is damaged: {damage}."))
            .chain(unnamed.warning())
            .collect(),
    };
    let mut details = self_extracting::details(start);
    details.extend([
        FormatDetail::new("Read with", "ArcForge (delharc)".into()),
        FormatDetail::new(
            "Header levels",
            levels
                .iter()
                .map(u8::to_string)
                .collect::<Vec<_>>()
                .join(", "),
        ),
        FormatDetail::new(
            "Methods",
            methods.into_iter().collect::<Vec<_>>().join(", "),
        ),
        FormatDetail::new("Checks", super::CHECKS.join(" ")),
    ]);
    Ok(OpenedArchive {
        format: "lha".into(),
        metadata_revision: format!("{:x}", hash.finalize()),
        contents,
        disabled: Vec::new(),
        session: Arc::new(Session {
            source,
            members,
            items,
            opened_read: reader.bytes_read(),
            details,
            damage,
        }),
    })
}

/// Where the next whole header is, when a zero byte at `at` ends the archive
/// before all of its files: one that stands between two files, or in place of
/// the size of a header. Only the bytes right behind it are searched, and
/// those behind the data of the file that the header at `at` is for.
fn more_files(reader: &mut BudgetReader, at: u64) -> Result<Option<u64>, ArchiveError> {
    const SEARCHED: u64 = 1024 * 1024;
    const TRIED: usize = 256;
    const HEAD: usize = 22;
    let mut places = vec![at + 1];
    let mut window = Vec::new();
    reader.seek(SeekFrom::Start(at))?;
    (&mut *reader).take(HEAD as u64).read_to_end(&mut window)?;
    if let [_, _, a, b, c, d, e, size @ ..] = &window[..]
        && let Some(size) = size.first_chunk()
        && Codec::new(&[*a, *b, *c, *d, *e]).is_some()
    {
        places.push(at + HEAD as u64 + u64::from(u32::from_le_bytes(*size)));
    }
    let mut tried = 0;
    for from in places {
        reader.check()?;
        reader.seek(SeekFrom::Start(from))?;
        window.clear();
        (&mut *reader)
            .take(SEARCHED + HEAD as u64)
            .read_to_end(&mut window)?;
        for (index, head) in window.windows(HEAD).enumerate() {
            let method = [head[2], head[3], head[4], head[5], head[6]];
            if head[0] == 0 || Codec::new(&method).is_none() {
                continue;
            }
            tried += 1;
            if tried > TRIED {
                return Ok(None);
            }
            let start = from + index as u64;
            match read_header(reader, &mut Sha256::new(), start, 64 * 1024) {
                Ok(Next::Member { .. }) => return Ok(Some(start)),
                Ok(_) | Err(ArchiveError::LimitExceeded(_)) => {}
                Err(error) => return Err(error),
            }
        }
    }
    Ok(None)
}

/// What is wrong with the header at `at`, or none when it is padding: some
/// programs write no end, and padding then comes right after the last file.
fn damaged_header(
    reader: &mut BudgetReader,
    at: u64,
    problem: &str,
) -> Result<Option<String>, ArchiveError> {
    if reader.ends_in_padding(at)? {
        return Ok(None);
    }
    Ok(Some(format!(
        "the header at byte {at} {problem}, and nothing from there on is listed"
    )))
}

fn shown_method(member: &Member) -> String {
    let method = String::from_utf8_lossy(&member.method);
    match member.codec {
        Codec::Lhark => format!("{method} (LHARK)"),
        Codec::NotRead => format!("{method} (not read)"),
        _ => method.into_owned(),
    }
}

/// What a header says that cannot be true, whatever the data is.
fn contradiction(member: &Member) -> Option<&'static str> {
    use CompressionMethod::{Lh0, Lz4, Pm0};
    match member.codec {
        Codec::Nothing if member.packed != 0 || member.size != 0 || member.crc != 0 => {
            Some("it is a folder or a link, but its header has the size or the CRC-16 of a file")
        }
        Codec::Known(Lh0 | Lz4 | Pm0) if member.packed != member.size => {
            Some("it is stored, but its two sizes are not the same")
        }
        _ => None,
    }
}

/// The MacBinary header of a member that MacLHA packed. This decodes the
/// first bytes of the member.
///
/// MacLHA packs every file as MacBinary, and no field of the LHA header says
/// so. From level 1 on the header names the system, and at level 0 nothing
/// does. A MacBinary file that someone packed as it was usually has a name of
/// its own, such as `Font.bin`, and stays the file it is.
fn mac_file(
    reader: &mut BudgetReader,
    header: &LhaHeader,
    member: &Member,
    raw: &MemberName<'_>,
    (limits, meter): (&ArchiveLimits, &ReadMeter),
) -> Result<Option<macbinary::Header>, ArchiveError> {
    let possible = match header.level {
        0 => header.extended_area.is_empty(),
        _ => header.os_type == MAC,
    };
    let name = &raw.path[raw.directory_len..];
    if !possible
        || matches!(name, b"" | b"." | b"..")
        || matches!(member.codec, Codec::Nothing | Codec::NotRead)
        || member.problem.is_some()
        || member.size < macbinary::Header::LEN as u64
    {
        return Ok(None);
    }
    limits.decoder_memory.check(member.codec.window())?;
    for codec in [Some(member.codec), member.codec.namesake()]
        .into_iter()
        .flatten()
    {
        if let Some(budget) = &meter.traversal {
            budget.charge_decoded(macbinary::Header::LEN as u64)?;
        }
        let first = stream::first_bytes(reader, member, codec, macbinary::Header::LEN)?;
        let mac = macbinary::Header::find(&first)
            .filter(|mac| mac.raw_name == name && mac.fills(member.size));
        if mac.is_some() {
            return Ok(mac);
        }
    }
    Ok(None)
}

/// Turn the entry of a Mac file into its data fork, and return the entry
/// `._name` for the rest, when there is a rest.
fn split(
    (entry, item): &mut (ArchiveEntry, Item),
    mac: &macbinary::Header,
) -> Result<Option<(ArchiveEntry, Item)>, ArchiveError> {
    let resource = mac.resource;
    // The slashes of the name itself are colons by now.
    let (folder, name) = match entry.name.display.rsplit_once('/') {
        Some((folder, name)) => (format!("{folder}/"), name.to_owned()),
        None => (String::new(), entry.name.display.clone()),
    };
    let checksum = std::mem::take(&mut entry.container.checksums);
    let note = checksum.first().map(|crc| {
        FormatDetail::new(
            "Packed as",
            format!(
                "MacBinary, with a CRC-16 of {} over the header and both forks",
                crc.value
            ),
        )
    });
    entry.size = mac.data.len;
    entry.container.size = Some(mac.data.len);
    item.at = mac.data.at;
    item.size = mac.data.len;
    item.details.extend(note);
    item.details.extend(mac.details());
    item.details.extend(mac::finder_details(&mac.finder_info));

    let Some(holds) = mac::sidecar_detail(&mac.finder_info, resource.len, 0, &name) else {
        return Ok(None);
    };
    let head = apple_double::layout(mac.finder_info, &[], resource.len).map_err(invalid)?;
    let item = Item {
        member: item.member,
        head,
        at: resource.at,
        size: resource.len,
        comment: None,
        details: vec![holds],
    };
    let mut entry = entry.clone();
    entry.name.display = format!("{folder}._{name}");
    entry.raw_comment_hex.clear();
    entry.size = item.len();
    entry.container.size = Some(item.len());
    // The packed size is that of both forks and belongs to the file.
    entry.compressed_size = 0;
    entry.container.packed_size = None;
    Ok(Some((entry, item)))
}

/// Entries that say no name. One of them is no reason to refuse the others.
#[derive(Default)]
struct Unnamed {
    files: u32,
    folders: u32,
}

impl Unnamed {
    /// Make the path of `entry` one that a file can have. `false` for a folder
    /// without a name: it stands for the place the archive is extracted to.
    fn settle(&mut self, entry: &mut ArchiveEntry) -> bool {
        let path = entry.name.display.trim_start_matches('/');
        let rooted = path.len() < entry.name.display.len();
        if entry.is_directory && path.is_empty() {
            self.folders += 1;
            return false;
        }
        let mut path = path.to_owned();
        if rooted {
            entry.warnings.push(
                "The stored path starts at the root of a disk. ArcForge shows it without that."
                    .into(),
            );
        }
        if !entry.is_directory && (path.is_empty() || path.ends_with('/')) {
            self.files += 1;
            let name = match self.files {
                1 => "Unnamed file".to_owned(),
                n => format!("Unnamed file {n}"),
            };
            entry.warnings.push(format!(
                "The archive has no name for this file. ArcForge shows it as “{name}”."
            ));
            path.push_str(&name);
        }
        entry.name.display = path;
        true
    }

    fn warning(&self) -> Option<String> {
        match self.folders {
            0 => None,
            1 => Some("One folder has no name in the archive and is not listed.".into()),
            n => Some(format!(
                "{n} folders have no name in the archive and are not listed."
            )),
        }
    }
}

struct MemberName<'a> {
    path: Vec<u8>,
    directory_len: usize,
    comment: &'a [u8],
}

fn raw_path(header: &LhaHeader) -> MemberName<'_> {
    let mut extended: &[u8] = &[];
    let mut directory: &[u8] = &[];
    let mut comment: &[u8] = &[];
    for ext in header.iter_extra() {
        match ext {
            [1, value @ ..] => extended = value,
            [2, value @ ..] => directory = value,
            [0x3f | 0x71, value @ ..] if comment.is_empty() => comment = value,
            _ => {}
        }
    }
    // Only the Amiga and generic level-0 forms allow an inline comment.
    // Other embedded NULs still reach the shared invalid-name policy.
    let os = header.parse_os_type();
    let amiga = os == Ok(OsType::Amiga);
    let fallback = extended.is_empty() || (amiga && extended.starts_with(&[0]));
    let mut name = if fallback {
        &*header.filename
    } else {
        extended
    };
    if (amiga || (header.level == 0 && os == Ok(OsType::Generic)))
        && let Some(nul) = name.iter().position(|&b| b == 0)
    {
        if comment.is_empty() {
            comment = &name[nul + 1..];
        }
        name = &name[..nul];
    }
    if header.compression.starts_with(b"-pm") && comment.is_empty() {
        // PMarc has level 0 only and puts the comment after the header's
        // CRC, where LHA has the name of the system.
        comment = &header.extended_area;
    }
    let mut path = Vec::with_capacity(directory.len() + name.len());
    path.extend_from_slice(directory);
    path.extend_from_slice(name);
    MemberName {
        path,
        directory_len: directory.len(),
        comment,
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(out, "{byte:02x}").expect("writing to a string");
    }
    out
}

/// How the bytes of a member's name and comment become text.
struct Text {
    choice: FilenameChoice,
    /// The encoding comes from the system in the header, not from the user.
    detected: bool,
    mac: bool,
}

impl Text {
    fn new(header: &LhaHeader, mut choice: FilenameChoice, mac: bool) -> Self {
        let mac = mac || header.os_type == MAC;
        let detected =
            choice.encoding.is_none() && (mac || matches!(header.os_type, b'M' | b'W' | b'w'));
        if detected {
            choice.encoding = Some(FilenameEncoding::ShiftJis);
        }
        Self {
            choice,
            detected,
            mac,
        }
    }

    fn decode(&self, bytes: &[u8]) -> NameResolution {
        let mut text = part::resolve(bytes, false, self.choice);
        if self.detected && self.mac && !bytes.is_ascii() && !bytes.contains(&0) {
            // MacLHA is a Japanese program, but its header does not say which
            // script a name uses. A byte pair is what tells Shift-JIS from Mac
            // Roman: half-width kana are single bytes that Mac Roman uses for
            // quotes and signs.
            let pairs = text
                .display
                .chars()
                .any(|c| !c.is_ascii() && !('\u{ff61}'..='\u{ff9f}').contains(&c));
            if text.provenance == NameProvenance::EscapedBytes || !pairs {
                text.display = mac::mac_roman(bytes);
                text.encoding = None;
                text.provenance = NameProvenance::DetectedEncoding;
                text.state = NameState::Resolved;
                text.diagnostics.clear();
            }
        }
        if self.detected && text.provenance == NameProvenance::UserFallback {
            text.provenance = NameProvenance::DetectedEncoding;
        }
        text
    }

    fn comment(&self, raw: &[u8]) -> Option<Comment> {
        let raw = raw.split(|&byte| byte == 0).next()?;
        if raw.is_empty() {
            return None;
        }
        let text = self.decode(raw);
        (text.provenance != NameProvenance::EscapedBytes).then(|| Comment {
            encoding: match text.encoding {
                Some(encoding) => encoding.codec().canonical_name,
                None if raw.is_ascii() => "ascii",
                None => "macintosh",
            },
            text: text.display,
        })
    }
}

fn entry(
    header: &LhaHeader,
    mut raw_name: MemberName<'_>,
    member: &mut Member,
    offset: u64,
    policy: &FilenamePolicy,
    id: EntryId,
    mac: Option<&macbinary::Header>,
) -> (ArchiveEntry, Item) {
    let directory = member.codec == Codec::Nothing;
    let marked_link = header.parse_unix_permissions().is_some_and(|p| p.is_link());
    let symlink = marked_link && directory;
    let mode = member.mode;
    let raw = &mut raw_name.path;
    let mut separator = if symlink {
        raw.iter().position(|&b| b == b'|')
    } else {
        None
    };
    let original = hex(&raw[..separator.unwrap_or(raw.len())]);
    // The directory extension can contain both the link and its target.
    // Normalize separators only after preserving the original name.
    for byte in &mut raw[..raw_name.directory_len] {
        if *byte == 0xff {
            *byte = b'/';
        }
    }
    let text = Text::new(header, policy.choice_for(id), mac.is_some());
    if mac.is_some() {
        // On a Mac a slash is an ordinary character of a name.
        for byte in &mut raw[raw_name.directory_len..] {
            if *byte == b'/' {
                *byte = b':';
            }
        }
    }
    if (1..raw.len()).contains(&raw_name.directory_len)
        && !matches!(raw[raw_name.directory_len - 1], b'/' | b'\\')
    {
        // LhA for Amiga leaves out the separator after the last folder.
        raw.insert(raw_name.directory_len, b'/');
        separator = separator.map(|at| at + usize::from(at >= raw_name.directory_len));
    }
    if text.mac && raw_name.directory_len > 0 && raw.len() > 1 && raw[0] == b'/' {
        // MacLHA starts a full path so. It begins with the name of a disk,
        // and a Mac has nothing above that.
        raw.remove(0);
        separator = separator.map(|at| at.saturating_sub(1));
    }
    let resolve = |bytes: &[u8]| {
        let mut name = text.decode(bytes);
        if mac.is_none() {
            name.separate_backslashes();
        }
        name
    };
    let target = separator
        .map(|sep| &raw[sep + 1..])
        .filter(|target| !target.is_empty())
        .map(resolve)
        .filter(|target| target.provenance != NameProvenance::EscapedBytes);
    if symlink && target.is_none() {
        member
            .problem
            .get_or_insert("it is a link, but its header has no target that can be read");
    }
    let path = &raw[..separator.unwrap_or(raw.len())];
    let link = symlink.then(|| EntryLink::Symbolic {
        target: target.map(|target| target.display),
        directory: None,
        junction: false,
    });
    let mut name = resolve(path);
    let kind = if symlink {
        EntryKind::Symlink
    } else if directory {
        if !name.display.ends_with('/') {
            name.display.push('/');
        }
        EntryKind::Directory
    } else {
        EntryKind::File
    };
    let (utc_seconds, dos_seconds) = match header.parse_last_modified() {
        TimestampResult::Utc(time) => (Some(time.timestamp()), None),
        TimestampResult::Naive(time) => (None, Some(time.and_utc().timestamp())),
        TimestampResult::None => (None, None),
    };
    let modified = utc_seconds.or(dos_seconds).and_then(part::utc_text);
    let size = if directory { 0 } else { member.size };
    let packed = member.packed;
    let mut warnings: Vec<String> = member.unread().into_iter().collect();
    if marked_link && !symlink {
        warnings.push(
            "The archive calls this a link, but packs it as a file. ArcForge shows the file."
                .into(),
        );
    }
    if let Some(problem) = member.problem {
        warnings.push(format!("This entry is damaged: {problem}."));
    }
    let item = Item {
        member: 0,
        head: Vec::new(),
        at: 0,
        size,
        comment: text.comment(raw_name.comment),
        details: Vec::new(),
    };
    let entry = ArchiveEntry {
        id,
        name,
        raw_name_hex: original.clone(),
        raw_local_name_hex: original,
        raw_extra_hex: String::new(),
        raw_local_extra_hex: String::new(),
        raw_comment_hex: hex(raw_name.comment),
        flags: 0,
        local_flags: 0,
        compressed_size: packed,
        size,
        compression_method: 0,
        crc32: 0,
        kind,
        unix_mode: mode,
        posix_permissions: mode.map(|m| m & 0o7777),
        is_directory: kind == EntryKind::Directory,
        encrypted: false,
        local_header_offset: offset,
        modified,
        modified_time: ModifiedTime {
            utc_seconds,
            dos_seconds,
        },
        warnings,
        container: EntryFacts {
            size: Some(size),
            packed_size: Some(packed),
            checksums: vec![EntryChecksum {
                algorithm: ChecksumAlgorithm::Crc16,
                value: format!("{:04x}", member.crc),
            }],
            codec: Some(member.codec_id()),
        },
        link,
    };
    (entry, item)
}
