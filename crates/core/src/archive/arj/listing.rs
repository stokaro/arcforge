//! The files of an ARJ archive: read from their headers when it opens,
//! decoded one at a time later.

use std::collections::BTreeSet;
use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;

use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use super::format::{
    Body, FLAG_GARBLED, FLAG_PATHSYM, FLAG_VOLUME, HOST_MSDOS, HOST_OS2, Header, Headers, Next,
    TYPE_BINARY, TYPE_CHAPTER_LABEL, TYPE_DIRECTORY, TYPE_MAIN, TYPE_TEXT, TYPE_VOLUME_LABEL,
};
use super::{FORMAT, METHODS, decode, invalid};
use crate::archive::derived::dos_time;
use crate::archive::members::keys::{Protection, Xor};
use crate::archive::members::window::WINDOW;
use crate::archive::members::{
    CHUNK, Costs, Decoded, MemberFormat, MemberSession, comment, entries, hex,
};
use crate::archive::provider::BudgetReader;
use crate::archive::registry::{ArchiveContents, OpenedArchive};
use crate::archive::source::{ReadMeter, ReadSource};
use crate::archive::tar::part;
use crate::archive::{
    ArchiveEntry, ArchiveError, ArchiveLimits, ArchivePassword, CancellationToken, EntryChecksum,
    EntryFacts, EntryId, EntryKind, FilenamePolicy, FormatDetail, ModifiedTime, OpenPhase,
    OpenProgress, OpenProgressSink, ProviderMetadataProperties, UnsupportedLayout,
};

/// The newest version of ARJ a file may need. ARJ 3.10, whose files the
/// reader was compared with, calls itself version 11 and needs version 1
/// for everything it writes with methods 0 to 4.
const NEWEST_VERSION: u8 = 11;
/// The newest encryption version that is ARJ's own garbling. Later ones are
/// GOST 28147-89.
const GARBLED_VERSION: u8 = 1;

#[derive(Debug)]
pub(super) struct File {
    at: u64,
    data_at: u64,
    body: Body,
    extended: u32,
    /// Why ArcForge does not read it.
    refusal: Option<String>,
}

impl File {
    fn is_directory(&self) -> bool {
        self.body.file_type() == TYPE_DIRECTORY
    }

    fn is_encrypted(&self) -> bool {
        self.body.flags() & FLAG_GARBLED != 0 && self.body.packed() > 0
    }

    fn method(&self) -> Option<&'static str> {
        (!self.is_directory())
            .then(|| METHODS.get(usize::from(self.body.method())).copied())
            .flatten()
    }
}

/// Why ArcForge does not read the file of `body`. `encryption` is the version
/// that the main header has.
fn refusal(body: &Body, encryption: u8) -> Option<String> {
    let has_data = body.packed() != 0 || body.size() != 0;
    match body.file_type() {
        TYPE_BINARY | TYPE_TEXT => {}
        TYPE_DIRECTORY if !has_data => return None,
        TYPE_DIRECTORY => return Some("ARJ folders with data of their own are not read".into()),
        other => return Some(format!("ARJ files of type {other} are not read")),
    }
    if body.flags() & FLAG_GARBLED != 0 && body.packed() > 0 && encryption > GARBLED_VERSION {
        return Some(format!(
            "the file is encrypted with GOST (ARJ encryption version {encryption}), which ArcForge does not read"
        ));
    }
    if body.needs_version() > NEWEST_VERSION {
        return Some(format!(
            "the file needs version {} of ARJ, and ArcForge reads up to version {NEWEST_VERSION}",
            body.needs_version()
        ));
    }
    if usize::from(body.method()) >= METHODS.len() {
        return Some(format!(
            "the file uses ARJ method {}, and ArcForge reads methods 0 to 4",
            body.method()
        ));
    }
    None
}

#[derive(Debug)]
pub(super) struct Archive {
    main: Body,
    files: Vec<File>,
    /// The labels of volumes and chapters, which are no files.
    volume_labels: Vec<Vec<u8>>,
    chapter_labels: Vec<Vec<u8>>,
    /// Where the end mark ends, and how many bytes come after it.
    after: Option<(u64, u64)>,
    damage: Option<String>,
}

/// A name for a message or a fact, which no filename policy reaches.
fn plain(raw: &[u8]) -> String {
    part::resolve(raw, false, Default::default()).display
}

/// Volumes hold pieces of one archive. One of them alone would list whole
/// files and pieces as if they were all of it.
fn volumes() -> ArchiveError {
    ArchiveError::UnsupportedLayout(UnsupportedLayout::ArjVolume)
}

impl Archive {
    fn read(
        reader: &mut BudgetReader,
        limits: &ArchiveLimits,
        progress: &OpenProgressSink,
    ) -> Result<(Self, String), ArchiveError> {
        let length = reader.len();
        let mut hash = Sha256::new();
        hash.update(b"ArcForge ARJ v1");
        hash.update(length.to_le_bytes());
        let mut headers = Headers::new(reader, hash);
        let main = match headers.read(0)? {
            Next::Header(main) if main.body.file_type() == TYPE_MAIN => main,
            Next::Header(_) | Next::End(_) => return Err(invalid("it has no main header")),
            Next::Damaged(problem) => return Err(invalid(format!("the main header {problem}"))),
        };
        if main.body.flags() & FLAG_VOLUME != 0 {
            return Err(volumes());
        }
        if main.body.needs_version() > NEWEST_VERSION {
            return Err(ArchiveError::Unsupported(format!(
                "the archive needs version {} of ARJ, and ArcForge reads up to version {NEWEST_VERSION}",
                main.body.needs_version()
            )));
        }
        let encryption = main.body.encryption_version();
        let mut archive = Self {
            main: main.body,
            files: Vec::new(),
            volume_labels: Vec::new(),
            chapter_labels: Vec::new(),
            after: None,
            damage: None,
        };
        let mut metadata = 0_u64;
        let mut records = 0_u64;
        let mut at = main.end;
        loop {
            let Header {
                at: header_at,
                body,
                end,
                extended,
            } = match headers.read(at)? {
                Next::Header(header) => header,
                Next::End(end) => {
                    archive.after = (end < length).then(|| (end, length - end));
                    break;
                }
                Next::Damaged(_) if at >= length => {
                    archive.damage = Some(format!(
                        "the archive ends at byte {length} without its end mark, so its end can be missing"
                    ));
                    break;
                }
                Next::Damaged(problem) => {
                    archive.damage = Some(format!(
                        "the header at byte {at} {problem}, and nothing after it is listed"
                    ));
                    break;
                }
            };
            if body.flags() & FLAG_VOLUME != 0 || body.start_position() != 0 {
                return Err(volumes());
            }
            records += 1;
            if records > limits.max_entries {
                return Err(ArchiveError::LimitExceeded("ARJ entry count".into()));
            }
            metadata += 160 + (body.name.len() + body.comment.len()) as u64;
            if metadata > limits.max_metadata_bytes {
                return Err(ArchiveError::LimitExceeded("ARJ header bytes".into()));
            }
            let packed = u64::from(body.packed());
            let Some(next) = end.checked_add(packed).filter(|&next| next <= length) else {
                archive.damage = Some(format!(
                    "the data of “{}” at byte {end} goes on past the end of the archive, and nothing from there on is listed",
                    plain(&body.name)
                ));
                break;
            };
            match body.file_type() {
                TYPE_VOLUME_LABEL => archive.volume_labels.push(body.name),
                TYPE_CHAPTER_LABEL => archive.chapter_labels.push(body.name),
                _ => archive.files.push(File {
                    at: header_at,
                    data_at: end,
                    refusal: refusal(&body, encryption),
                    body,
                    extended,
                }),
            }
            at = next;
            progress.report(OpenProgress {
                entries: records,
                ..OpenProgress::bytes(OpenPhase::Reading, at, Some(length))
            });
        }
        let revision = format!("{:x}", headers.hash.finalize());
        Ok((archive, revision))
    }

    fn file(&self, id: EntryId) -> Option<&File> {
        usize::try_from(id).ok().and_then(|id| self.files.get(id))
    }

    /// Decode a file from `packed`, which gives its data without encryption.
    fn unpack(
        file: &File,
        packed: &mut dyn Read,
        output: &mut dyn Decoded,
    ) -> Result<(), ArchiveError> {
        let mut crc = crc32fast::Hasher::new();
        decode::unpack(
            file.body.method(),
            packed,
            u64::from(file.body.packed()),
            u64::from(file.body.size()),
            &mut |bytes| {
                crc.update(bytes);
                output.take(bytes)
            },
        )?;
        if crc.finalize() != file.body.crc() {
            return Err(invalid("a file does not match its CRC-32"));
        }
        Ok(())
    }

    /// The security envelope that follows the end mark, when what is there
    /// is one.
    fn security_envelope(&self) -> Option<u16> {
        let (end, count) = self.after?;
        let (at, length) = self.main.security_envelope()?;
        (u64::from(at) == end && u64::from(length) == count).then_some(length)
    }

    fn has_chapters(&self) -> bool {
        self.main.last_chapter() != 0 || !self.chapter_labels.is_empty()
    }

    fn warnings(&self) -> Vec<String> {
        let mut warnings = Vec::new();
        if let Some(damage) = &self.damage {
            warnings.push(format!("The archive is damaged: {damage}."));
        }
        if let Some(unlisted) = self.unlisted() {
            warnings.push(format!("The file has {unlisted}."));
        }
        if self.has_chapters() {
            warnings.push(
                "The archive has chapters, which ArcForge does not separate: the files of every chapter are in one list."
                    .into(),
            );
        }
        warnings
    }

    fn facts(&self) -> Vec<FormatDetail> {
        let mut facts = Vec::new();
        let mut fact = |label, value: String| {
            if !value.is_empty() {
                facts.push(FormatDetail::new(label, value));
            }
        };
        fact("Original name", plain(&self.main.name));
        fact(
            "Written by ARJ version",
            self.main.archiver_version().to_string(),
        );
        fact("Host system", host(self.main.host()));
        for (label, time) in [
            ("Created", self.main.time()),
            ("Changed", self.main.archive_modified()),
        ] {
            fact(label, time_of(&self.main, time).2.unwrap_or_default());
        }
        let methods: BTreeSet<&str> = self.files.iter().filter_map(File::method).collect();
        fact(
            "Methods",
            methods.into_iter().collect::<Vec<_>>().join(", "),
        );
        let encrypted = self.files.iter().filter(|file| file.is_encrypted()).count();
        if encrypted > 0 {
            fact("Encrypted files", encrypted.to_string());
            fact(
                "Encryption version",
                self.main.encryption_version().to_string(),
            );
        }
        if self.main.last_chapter() != 0 {
            fact("Last chapter", self.main.last_chapter().to_string());
        }
        if let Some(length) = self.security_envelope() {
            fact(
                "ARJ security envelope",
                format!("{length} bytes, not checked"),
            );
        }
        for (label, names) in [
            ("Volume labels", &self.volume_labels),
            ("Chapters", &self.chapter_labels),
        ] {
            if !names.is_empty() {
                facts.push(FormatDetail::list(
                    label,
                    names.iter().map(|name| plain(name)).collect(),
                ));
            }
        }
        facts.push(FormatDetail::new("Checks", self.checks().join(" ")));
        facts
    }
}

fn host(host: u8) -> String {
    match host {
        0 => "MS-DOS",
        1 => "PrimeOS",
        2 => "Unix",
        3 => "Amiga",
        4 => "Macintosh",
        5 => "OS/2",
        6 => "Apple GS",
        7 => "Atari ST",
        8 => "NeXT",
        9 => "VAX VMS",
        10 => "Windows 95",
        11 => "Windows",
        other => return format!("Number {other}"),
    }
    .into()
}

/// A time field of `body` as UTC or DOS seconds, and as text. Zero is no
/// time.
fn time_of(body: &Body, raw: u32) -> (Option<i64>, Option<i64>, Option<String>) {
    if raw == 0 {
        return (None, None, None);
    }
    if body.unix_times() {
        let seconds = i64::from(raw);
        return (Some(seconds), None, part::utc_text(seconds));
    }
    let (seconds, text) = dos_time((raw >> 16) as u16, raw as u16);
    (None, seconds, text)
}

/// The attribute bits of DOS and OS/2.
fn attributes(mode: u16) -> String {
    [
        (0x01, "read-only"),
        (0x02, "hidden"),
        (0x04, "system"),
        (0x20, "archive"),
    ]
    .iter()
    .filter(|(bit, _)| mode & bit != 0)
    .map(|&(_, name)| name)
    .collect::<Vec<_>>()
    .join(", ")
}

fn entry(file: &File, id: EntryId, policy: &FilenamePolicy) -> ArchiveEntry {
    let body = &file.body;
    let mut name = part::resolve(&body.name, false, policy.choice_for(id));
    // A program on Unix keeps a backslash as a part of a name, when it says
    // that it turned the separators into `/`.
    if body.flags() & FLAG_PATHSYM == 0 || !body.unix_times() {
        name.separate_backslashes();
    }
    let directory = file.is_directory();
    if directory && !name.display.ends_with('/') {
        name.display.push('/');
    }
    let (utc_seconds, dos_seconds, modified) = time_of(body, body.time());
    // The bits above the permissions are not those of a Unix mode.
    let permissions =
        Some(u32::from(body.access_mode()) & 0o777).filter(|&mode| body.unix_times() && mode != 0);
    let kind = if directory {
        EntryKind::Directory
    } else {
        EntryKind::File
    };
    let size = u64::from(body.size());
    let packed = u64::from(body.packed());
    ArchiveEntry {
        id,
        raw_name_hex: hex(&body.name),
        raw_local_name_hex: hex(&body.name),
        raw_extra_hex: String::new(),
        raw_local_extra_hex: String::new(),
        raw_comment_hex: hex(&body.comment),
        flags: 0,
        local_flags: 0,
        compressed_size: packed,
        size,
        compression_method: 0,
        crc32: body.crc(),
        kind,
        unix_mode: permissions.map(|mode| mode | if directory { 0o040_000 } else { 0o100_000 }),
        posix_permissions: permissions,
        is_directory: directory,
        encrypted: file.is_encrypted(),
        local_header_offset: file.at,
        modified,
        modified_time: ModifiedTime {
            utc_seconds,
            dos_seconds,
        },
        warnings: file
            .refusal
            .iter()
            .map(|reason| format!("Not read: {reason}."))
            .collect(),
        container: EntryFacts {
            size: Some(size),
            packed_size: Some(packed),
            checksums: (!directory)
                .then(|| EntryChecksum::crc32(body.crc()))
                .into_iter()
                .collect(),
            codec: file.method().map(Into::into),
        },
        link: None,
        name,
    }
}

impl MemberFormat for Archive {
    const NAME: &'static str = "ARJ";
    const CHECKSUMS: bool = true;
    const PASSWORDS: bool = true;
    type State = ();

    fn costs(&self, id: EntryId) -> Option<Costs> {
        let file = self.file(id)?;
        let packed = file.is_directory() || file.body.method() == 0;
        Some(Costs {
            size: Some(u64::from(file.body.size())),
            packed: u64::from(file.body.packed()),
            memory: if packed { 0 } else { (WINDOW + CHUNK) as u64 },
            before: 0,
        })
    }

    fn is_directory(&self, id: EntryId) -> bool {
        self.file(id).is_some_and(File::is_directory)
    }

    fn refusal(&self, id: EntryId) -> Option<&str> {
        self.file(id)?.refusal.as_deref()
    }

    fn decode(
        &self,
        id: EntryId,
        (): &mut (),
        reader: &mut BudgetReader,
        output: &mut dyn Decoded,
    ) -> Result<(), ArchiveError> {
        let file = self.file(id).ok_or(ArchiveError::EntryNotFound(id))?;
        reader.check()?;
        if file.is_directory() {
            return Ok(());
        }
        reader.seek(SeekFrom::Start(file.data_at))?;
        Self::unpack(file, reader, output)
    }

    fn protection(&self, id: EntryId) -> Protection {
        match self.file(id) {
            Some(file) if file.is_encrypted() && file.refusal.is_none() => Protection::Encrypted,
            _ => Protection::None,
        }
    }

    /// ARJ garbles the packed data: each byte of the password, plus one byte
    /// that the header has, is combined with it by XOR.
    fn decrypt(
        &self,
        id: EntryId,
        password: &ArchivePassword,
        (): &mut (),
        reader: &mut BudgetReader,
        output: &mut dyn Decoded,
    ) -> Result<(), ArchiveError> {
        let file = self.file(id).ok_or(ArchiveError::EntryNotFound(id))?;
        reader.check()?;
        reader.seek(SeekFrom::Start(file.data_at))?;
        let modifier = file.body.password_modifier();
        let key = password
            .expose()
            .iter()
            .map(|byte| byte.wrapping_add(modifier))
            .collect::<Vec<_>>();
        Self::unpack(file, &mut Xor::new(reader, Zeroizing::new(key)), output)
    }

    fn properties(&self, entry: Option<EntryId>) -> ProviderMetadataProperties {
        let file = entry.and_then(|id| self.file(id));
        let (decoded_comment, comment_encoding) =
            comment(&file.map_or(&self.main, |file| &file.body).comment);
        let format_details = match file {
            None => self.facts(),
            Some(file) => details(file),
        };
        ProviderMetadataProperties {
            header_encrypted: entry.is_none().then_some(false),
            volume_count: entry.is_none().then_some(1),
            decoded_comment,
            comment_encoding,
            format_details,
        }
    }

    fn checks(&self) -> Vec<String> {
        vec![
            "Opening compares each header with its CRC-32.".into(),
            "Reading a file compares it with its CRC-32.".into(),
        ]
    }

    fn count(&self) -> usize {
        self.files.len()
    }

    fn entry(&self, id: EntryId, policy: &FilenamePolicy) -> Option<ArchiveEntry> {
        self.file(id).map(|file| entry(file, id, policy))
    }

    fn damage(&self) -> Option<String> {
        self.damage.clone()
    }

    fn unlisted(&self) -> Option<String> {
        let (at, count) = self.after?;
        self.security_envelope().is_none().then(|| {
            format!("{count} bytes after the archive ends at {at}, which are no part of it")
        })
    }
}

/// What Info shows for a file.
fn details(file: &File) -> Vec<FormatDetail> {
    let body = &file.body;
    let mut details = Vec::new();
    let mut detail = |label, value: String| {
        if !value.is_empty() {
            details.push(FormatDetail::new(label, value));
        }
    };
    if !file.is_directory() {
        detail(
            "Kind",
            match body.file_type() {
                TYPE_BINARY => "Binary".into(),
                TYPE_TEXT => "Text, kept with its line ends as stored".into(),
                other => format!("Number {other}"),
            },
        );
        detail("Method", body.method().to_string());
    }
    detail("Host system", host(body.host()));
    if body.unix_times() {
        let mode = body.access_mode() & 0o777;
        detail("Mode", format!("{mode:03o}"));
    } else if matches!(body.host(), HOST_MSDOS | HOST_OS2 | 10 | 11) {
        detail("Attributes", attributes(body.access_mode()));
    }
    detail("Needs ARJ version", body.needs_version().to_string());
    if file.extended > 0 {
        detail("Extended headers", format!("{}, not read", file.extended));
    }
    details
}

pub(super) fn open(
    source: Arc<dyn ReadSource>,
    meter: &ReadMeter,
    policy: &FilenamePolicy,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    password: Option<&ArchivePassword>,
    progress: &OpenProgressSink,
) -> Result<OpenedArchive, ArchiveError> {
    cancel.check()?;
    source.check_unchanged()?;
    let mut reader =
        BudgetReader::over_source(Arc::clone(&source), Some(meter.clone()), limits, cancel);
    let (archive, metadata_revision) = Archive::read(&mut reader, limits, progress)?;
    let entries = entries(&archive, policy, cancel, progress)?;
    source.check_unchanged()?;
    let uncompressed_size = entries
        .iter()
        .fold(0_u64, |sum, entry| sum.saturating_add(entry.size));
    let contents = ArchiveContents {
        entries,
        compressed_size: source.len(),
        uncompressed_size,
        comment_hex: hex(&archive.main.comment),
        warnings: archive.warnings(),
    };
    Ok(OpenedArchive {
        format: FORMAT.into(),
        metadata_revision,
        contents,
        disabled: Vec::new(),
        session: Arc::new(
            MemberSession::new(source, archive, reader.bytes_read()).with_password(password),
        ),
    })
}
