//! Parse raw LHA paths without the decoder's filesystem path sanitizer.
//! Unsafe names and duplicate records must reach the shared placement policy.

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::Arc;

use delharc::CompressionMethod;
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

/// Extended headers form a chain. Bound and hash it as it is read, before
/// the decoder can accumulate an arbitrary number of extensions.
struct HeaderReader<'a> {
    input: &'a mut BudgetReader,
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

/// Open the archive in `source`, which starts at `start` in its file.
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
    let mut unread = false;
    let mut unnamed = Unnamed::default();
    let mut size = 0u64;
    let mut header_bytes = 0u64;
    let mut hash = Sha256::new();
    hash.update(b"ArcForge LHA v1");
    hash.update(source.len().to_le_bytes());
    while reader.stream_position()? < reader.len() {
        reader.check()?;
        let offset = reader.stream_position()?;
        let mut input = HeaderReader {
            input: &mut reader,
            hash: &mut hash,
            left: (limits.max_metadata_bytes - header_bytes).min(16 * 1024 * 1024),
        };
        let Some(header) = LhaHeader::read(&mut input).map_err(|error| match error {
            delharc::LhaError::Io(error) => ArchiveError::from(error),
            other => invalid(other),
        })?
        else {
            break;
        };
        let data = reader.stream_position()?;
        header_bytes += data - offset;
        let end = data
            .checked_add(header.compressed_size)
            .filter(|end| *end <= reader.len())
            .ok_or_else(|| invalid("member extends past the end of the source"))?;
        let mut member = Member {
            start: data,
            method: header.compression,
            codec: Codec::new(&header.compression)
                .ok_or_else(|| invalid("the header names no method"))?,
            packed: header.compressed_size,
            size: header.original_size,
            crc: header.file_crc,
            level: header.level,
            mode: header.parse_unix_permissions().map(|p| u32::from(p.bits())),
            owner: header.parse_unix_uid_gid(),
        };
        if header.is_directory() && member.size == 0 {
            // Amiga programs store a folder as an empty file without a name.
            member.codec = Codec::Nothing;
        }
        check_sizes(&member)?;
        let raw = raw_path(&header);
        levels.insert(member.level);
        // Keep the original open-time integrity guarantee. Nothing needs
        // to survive this pass except offsets and checked metadata.
        let mac = if member.codec == Codec::NotRead {
            None
        } else {
            limits.decoder_memory.check(member.codec.window())?;
            let first = check_data(&mut reader, &mut member, &header, meter)?;
            mac_file(&header, &member, &raw, &first)
        };
        if member.codec != Codec::Nothing {
            methods.insert(shown_method(&member));
        }
        unread |= member.codec == Codec::NotRead;
        let id = entries.len() as EntryId;
        let mut found = vec![entry(
            &header,
            raw,
            &member,
            offset,
            policy,
            id,
            mac.as_ref(),
        )?];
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
        reader.seek(SeekFrom::Start(end))?;
        members.push(member);
        progress.report(OpenProgress::bytes(
            OpenPhase::Reading,
            end,
            Some(source.len()),
        ));
    }
    reader.check()?;
    source.check_unchanged()?;
    if entries.is_empty() && unnamed.folders == 0 {
        return Err(invalid("missing member header"));
    }
    let contents = ArchiveContents {
        entries,
        compressed_size: source.len(),
        uncompressed_size: size,
        comment_hex: String::new(),
        warnings: unnamed.warning().into_iter().collect(),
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
        FormatDetail::new(
            "Checked",
            if unread {
                "The CRC-16 of every member that ArcForge can read, when the archive opened"
            } else {
                "Every member's CRC-16 when the archive opened"
            }
            .into(),
        ),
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
        }),
    })
}

fn shown_method(member: &Member) -> String {
    let method = String::from_utf8_lossy(&member.method);
    match member.codec {
        Codec::Lhark => format!("{method} (LHARK)"),
        Codec::NotRead => format!("{method} (not read)"),
        _ => method.into_owned(),
    }
}

/// What the two sizes of a header say without the data.
fn check_sizes(member: &Member) -> Result<(), ArchiveError> {
    use CompressionMethod::{Lh0, Lz4, Pm0};
    match member.codec {
        Codec::Nothing if member.packed != 0 || member.size != 0 => {
            Err(invalid("directory contains data"))
        }
        Codec::Known(Lh0 | Lz4 | Pm0) if member.packed != member.size => {
            Err(invalid("stored member size mismatch"))
        }
        _ => Ok(()),
    }
}

/// Decode a member to check it, and return the start of its data.
///
/// LHARK wrote its own method under the name of LHA's `-lh7-`. Its headers
/// have level 1 and a space for the system, which other programs may have
/// too, so that only decides which of the two comes first. The CRC-16 decides
/// which one it is.
fn check_data(
    reader: &mut BudgetReader,
    member: &mut Member,
    header: &LhaHeader,
    meter: &ReadMeter,
) -> Result<Vec<u8>, ArchiveError> {
    const LH7: Codec = Codec::Known(CompressionMethod::Lh7);
    let mut check = |member: &Member| {
        if let Some(budget) = &meter.traversal {
            budget.charge_decoded(member.size)?;
        }
        let mut first = Vec::new();
        stream::decode(reader, member, |_, part| {
            let more = part.len().min(macbinary::Header::LEN - first.len());
            first.extend_from_slice(&part[..more]);
            Ok(())
        })?;
        Ok(first)
    };
    if member.codec != LH7 {
        return check(member);
    }
    let codecs = if header.level == 1 && header.os_type == b' ' {
        [Codec::Lhark, LH7]
    } else {
        [LH7, Codec::Lhark]
    };
    member.codec = codecs[0];
    let damage = match check(member) {
        Err(ArchiveError::InvalidArchive(damage)) => damage,
        result => return result,
    };
    member.codec = codecs[1];
    check(member).map_err(|error| match error {
        ArchiveError::InvalidArchive(_) => ArchiveError::InvalidArchive(damage),
        other => other,
    })
}

/// The MacBinary header of a member that MacLHA packed.
///
/// MacLHA packs every file as MacBinary, and no field of the LHA header says
/// so. From level 1 on the header names the system, and at level 0 nothing
/// does. A MacBinary file that someone packed as it was usually has a name of
/// its own, such as `Font.bin`, and stays the file it is.
fn mac_file(
    header: &LhaHeader,
    member: &Member,
    raw: &MemberName<'_>,
    first: &[u8],
) -> Option<macbinary::Header> {
    let possible = match header.level {
        0 => header.extended_area.is_empty(),
        _ => header.os_type == MAC,
    };
    let name = &raw.path[raw.directory_len..];
    if !possible || matches!(name, b"" | b"." | b"..") {
        return None;
    }
    macbinary::Header::find(first).filter(|mac| mac.raw_name == name && mac.fills(member.size))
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
    member: &Member,
    offset: u64,
    policy: &FilenamePolicy,
    id: EntryId,
    mac: Option<&macbinary::Header>,
) -> Result<(ArchiveEntry, Item), ArchiveError> {
    let directory = member.codec == Codec::Nothing;
    let symlink = header.parse_unix_permissions().is_some_and(|p| p.is_link());
    if symlink && !directory {
        return Err(invalid("symbolic link contains data"));
    }
    let mode = member.mode;
    let raw = &mut raw_name.path;
    let mut separator = if symlink {
        Some(
            raw.iter()
                .position(|&b| b == b'|')
                .ok_or_else(|| invalid("missing link target"))?,
        )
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
    let (path, link) = if let Some(sep) = separator {
        let target = &raw[sep + 1..];
        let resolved = resolve(target);
        if target.is_empty() || resolved.provenance == NameProvenance::EscapedBytes {
            return Err(invalid("invalid link target"));
        }
        (
            &raw[..sep],
            Some(EntryLink::Symbolic {
                target: Some(resolved.display),
                directory: None,
                junction: false,
            }),
        )
    } else {
        (raw.as_slice(), None)
    };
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
    let size = member.size;
    let packed = member.packed;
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
        warnings: member.unread().into_iter().collect(),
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
    Ok((entry, item))
}
