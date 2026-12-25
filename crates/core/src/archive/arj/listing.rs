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
use crate::archive::members::volumes::{Scheme, Set, SetName, SplitFile, Volume, VolumeReader};
use crate::archive::members::window::WINDOW;
use crate::archive::members::{
    CHUNK, Costs, Decoded, MemberFormat, MemberSession, comment, entries, hex,
};
use crate::archive::provider::BudgetReader;
use crate::archive::registry::{ArchiveContents, OpenedArchive};
use crate::archive::self_extracting::{self, Format, Placed};
use crate::archive::source::{Beside, ReadMeter, ReadSource, SetSource};
use crate::archive::tar::part;
use crate::archive::{
    ArchiveEntry, ArchiveError, ArchiveLimits, ArchivePassword, CancellationToken, EntryChecksum,
    EntryFacts, EntryId, EntryKind, FilenamePolicy, FormatDetail, ModifiedTime, OpenPhase,
    OpenProgress, OpenProgressSink, ProviderMetadataProperties,
};

/// The newest version of ARJ a file may need. ARJ 3.10, whose files the
/// reader was compared with, calls itself version 11 and needs version 1
/// for everything it writes with methods 0 to 4.
const NEWEST_VERSION: u8 = 11;
/// The newest encryption version that is ARJ's own garbling. Later ones are
/// GOST 28147-89.
const GARBLED_VERSION: u8 = 1;

pub(in crate::archive) const NAMES: Scheme = Scheme {
    archive: "arj",
    letter: 'a',
    program_letter: 'e',
    second: 1,
};

/// What one volume has of a file, or all of it. Each part is packed on its
/// own and has its own CRC-32.
#[derive(Clone, Debug)]
struct Part {
    /// Where its data starts.
    at: u64,
    method: u8,
    garbled: bool,
    password_modifier: u8,
    packed: u32,
    size: u32,
    crc: u32,
    /// The volume it is in, when the archive has several.
    volume: Option<String>,
}

#[derive(Debug)]
pub(super) struct File {
    at: u64,
    /// The header of its first part.
    body: Body,
    extended: u32,
    parts: Vec<Part>,
    /// Whether the last part is not the end of the file.
    goes_on: bool,
    /// Why ArcForge does not read it.
    refusal: Option<String>,
    /// Which part of a split file was not found.
    start_missing: Option<String>,
    end_missing: Option<String>,
}

impl File {
    fn is_directory(&self) -> bool {
        self.body.file_type() == TYPE_DIRECTORY
    }

    fn is_encrypted(&self) -> bool {
        self.parts.iter().any(|part| part.garbled)
    }

    fn method(&self) -> Option<&'static str> {
        (!self.is_directory())
            .then(|| METHODS.get(usize::from(self.body.method())).copied())
            .flatten()
    }

    fn size(&self) -> u64 {
        self.parts.iter().map(|part| u64::from(part.size)).sum()
    }

    fn packed(&self) -> u64 {
        self.parts.iter().map(|part| u64::from(part.packed)).sum()
    }

    fn is_complete(&self) -> bool {
        self.start_missing.is_none() && self.end_missing.is_none()
    }

    fn refusal(&self) -> Option<&str> {
        self.refusal
            .as_deref()
            .or(self.start_missing.as_deref())
            .or(self.end_missing.as_deref())
    }

    /// The CRC-32 of the whole file, from those of its parts.
    fn crc(&self) -> u32 {
        let mut whole = crc32fast::Hasher::new();
        for part in &self.parts {
            whole.combine(&crc32fast::Hasher::new_with_initial_len(
                part.crc,
                part.size.into(),
            ));
        }
        whole.finalize()
    }
}

impl SplitFile for File {
    fn shown(&self) -> String {
        plain(&self.body.name)
    }

    fn continues(&self) -> bool {
        self.body.start_position() != 0
    }

    fn goes_on(&self) -> bool {
        self.goes_on
    }

    fn goes_on_in(&self, next: &Self) -> bool {
        let end = u64::from(self.body.start_position()) + self.size();
        self.goes_on
            && self.body.name == next.body.name
            && self.body.time() == next.body.time()
            && self.body.file_type() == next.body.file_type()
            && end == u64::from(next.body.start_position())
    }

    fn append(&mut self, next: Self) {
        self.parts.extend(next.parts);
        self.goes_on = next.goes_on;
        self.end_missing = None;
        if self.refusal.is_none() {
            self.refusal = next.refusal;
        }
    }

    fn move_to(&mut self, start: u64, name: &str) {
        self.at += start;
        for part in &mut self.parts {
            part.at += start;
            part.volume = Some(name.to_owned());
        }
    }

    fn lacks_start(&mut self, reason: String) {
        self.start_missing = Some(reason);
    }

    fn lacks_end(&mut self, reason: String) {
        self.end_missing = Some(reason);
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

/// What one file of an archive says: all of it, or one volume.
#[derive(Debug)]
struct Listed {
    main: Body,
    files: Vec<File>,
    /// The labels of volumes and chapters, which are no files.
    volume_labels: Vec<Vec<u8>>,
    chapter_labels: Vec<Vec<u8>>,
    /// Where the end mark ends, and how many bytes come after it.
    after: Option<(u64, u64)>,
    damage: Option<String>,
    revision: [u8; 32],
}

/// The archive, whose files can be in several volumes.
#[derive(Debug)]
pub(super) struct Archive {
    files: Vec<File>,
    /// What each volume says, with its name when the archive has several.
    /// There is at least one.
    volumes: Vec<(Option<String>, Listed)>,
    /// What is wrong with other volumes of the set.
    problems: Vec<String>,
}

/// A name for a message or a fact, which no filename policy reaches.
fn plain(raw: &[u8]) -> String {
    part::resolve(raw, false, Default::default()).display
}

/// What the volumes of one open share: the limits count for all of them.
struct Opening<'a> {
    meter: &'a ReadMeter,
    limits: &'a ArchiveLimits,
    cancel: &'a CancellationToken,
    progress: &'a OpenProgressSink,
    records: u64,
    metadata: u64,
    bytes_read: u64,
    /// The volume that is read, from 1, and how many were found.
    volume: u64,
    volumes: Option<u64>,
}

impl VolumeReader for Opening<'_> {
    type Volume = Listed;

    fn after_program(
        &self,
        source: Arc<dyn ReadSource>,
    ) -> Result<Arc<dyn ReadSource>, ArchiveError> {
        let found = self_extracting::archive(
            Arc::clone(&source),
            Format::Arj,
            None,
            self.meter,
            self.limits,
            self.cancel,
        )?;
        Ok(found.map_or(source, |(archive, _)| archive))
    }

    /// Read the headers of an archive or of one volume.
    fn list(&mut self, source: &Arc<dyn ReadSource>) -> Result<Listed, ArchiveError> {
        source.check_unchanged()?;
        let mut reader = BudgetReader::over_source(
            Arc::clone(source),
            Some(self.meter.clone()),
            self.limits,
            self.cancel,
        );
        self.volume += 1;
        let listed = self.read(&mut reader);
        self.bytes_read += reader.bytes_read();
        listed
    }

    fn expect(&mut self, volumes: u64) {
        self.volumes = Some(volumes);
    }

    fn cancel(&self) -> &CancellationToken {
        self.cancel
    }
}

impl Opening<'_> {
    fn read(&mut self, reader: &mut BudgetReader) -> Result<Listed, ArchiveError> {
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
        if main.body.needs_version() > NEWEST_VERSION {
            return Err(ArchiveError::Unsupported(format!(
                "the archive needs version {} of ARJ, and ArcForge reads up to version {NEWEST_VERSION}",
                main.body.needs_version()
            )));
        }
        let encryption = main.body.encryption_version();
        let mut listed = Listed {
            main: main.body,
            files: Vec::new(),
            volume_labels: Vec::new(),
            chapter_labels: Vec::new(),
            after: None,
            damage: None,
            revision: [0; 32],
        };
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
                    listed.after = (end < length).then(|| (end, length - end));
                    break;
                }
                Next::Damaged(_) if at >= length => {
                    listed.damage = Some(format!(
                        "the archive ends at byte {length} without its end mark, so its end can be missing"
                    ));
                    break;
                }
                Next::Damaged(problem) => {
                    listed.damage = Some(format!(
                        "the header at byte {at} {problem}, and nothing after it is listed"
                    ));
                    break;
                }
            };
            self.records += 1;
            if self.records > self.limits.max_entries {
                return Err(ArchiveError::LimitExceeded("ARJ entry count".into()));
            }
            self.metadata += 240 + (body.name.len() + body.comment.len()) as u64;
            if self.metadata > self.limits.max_metadata_bytes {
                return Err(ArchiveError::LimitExceeded("ARJ header bytes".into()));
            }
            let packed = u64::from(body.packed());
            let Some(next) = end.checked_add(packed).filter(|&next| next <= length) else {
                listed.damage = Some(format!(
                    "the data of “{}” at byte {end} goes on past the end of the archive, and nothing from there on is listed",
                    plain(&body.name)
                ));
                break;
            };
            match body.file_type() {
                TYPE_VOLUME_LABEL => listed.volume_labels.push(body.name),
                TYPE_CHAPTER_LABEL => listed.chapter_labels.push(body.name),
                _ => listed.files.push(File {
                    at: header_at,
                    refusal: refusal(&body, encryption),
                    parts: vec![Part {
                        at: end,
                        method: body.method(),
                        garbled: body.flags() & FLAG_GARBLED != 0 && body.packed() > 0,
                        password_modifier: body.password_modifier(),
                        packed: body.packed(),
                        size: body.size(),
                        crc: body.crc(),
                        volume: None,
                    }],
                    goes_on: body.flags() & FLAG_VOLUME != 0,
                    start_missing: None,
                    end_missing: None,
                    body,
                    extended,
                }),
            }
            at = next;
            self.progress.report(OpenProgress {
                entries: self.records,
                volume: self.volumes.map_or(0, |_| self.volume),
                total_volumes: self.volumes.filter(|&found| found >= self.volume),
                ..OpenProgress::bytes(OpenPhase::Reading, at, Some(length))
            });
        }
        listed.revision = headers.hash.finalize().into();
        Ok(listed)
    }
}

impl Volume for Listed {
    type File = File;

    fn files(&mut self) -> &mut Vec<File> {
        &mut self.files
    }

    fn is_damaged(&self) -> bool {
        self.damage.is_some()
    }

    fn more(&self) -> Option<bool> {
        Some(self.main.flags() & FLAG_VOLUME != 0)
    }
}

impl Listed {
    /// The set that the file `name` is a volume of, and its number. `None`
    /// for an archive in one file.
    fn place(&self, name: &str) -> Option<(SetName, u32)> {
        let written = plain(&self.main.name);
        let written = written.rsplit(['/', '\\']).next().unwrap_or_default();
        let written = SetName::parse(&NAMES, written);
        let named = SetName::parse(&NAMES, name);
        let split = |file: &File| file.goes_on() || file.continues();
        if self.more() == Some(true) || self.files.iter().any(split) {
            let named = named.or(written);
            return Some(named.unwrap_or_else(|| (SetName::of_other(&NAMES, name), 0)));
        }
        // The last volume says so only when it starts with the rest of a
        // file. Then its names tell: that of the file, and the one ARJ wrote
        // in it.
        named.filter(|(_, number)| *number > 0 && written.is_some_and(|(_, number)| number > 0))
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

    fn unlisted(&self) -> Option<String> {
        let (at, count) = self.after?;
        self.security_envelope().is_none().then(|| {
            format!("{count} bytes after the archive ends at {at}, which are no part of it")
        })
    }
}

/// `what`, with the volume it is about when the archive has several.
fn about(volume: Option<&String>, what: &str) -> String {
    match volume {
        Some(name) => format!("“{name}”: {what}"),
        None => what.to_owned(),
    }
}

impl Archive {
    fn one(mut listed: Listed) -> Self {
        Self {
            files: std::mem::take(&mut listed.files),
            volumes: vec![(None, listed)],
            problems: Vec::new(),
        }
    }

    fn main(&self) -> &Body {
        &self.volumes[0].1.main
    }

    fn file(&self, id: EntryId) -> Option<&File> {
        usize::try_from(id).ok().and_then(|id| self.files.get(id))
    }

    /// Decode a part from `packed`, which gives its data without encryption.
    fn unpack(
        part: &Part,
        packed: &mut dyn Read,
        output: &mut dyn Decoded,
    ) -> Result<(), ArchiveError> {
        let mut crc = crc32fast::Hasher::new();
        decode::unpack(
            part.method,
            packed,
            u64::from(part.packed),
            u64::from(part.size),
            &mut |bytes| {
                crc.update(bytes);
                output.take(bytes)
            },
        )?;
        if crc.finalize() != part.crc {
            return Err(invalid(match &part.volume {
                Some(name) => format!("the part of a file in “{name}” does not match its CRC-32"),
                None => "a file does not match its CRC-32".into(),
            }));
        }
        Ok(())
    }

    /// Something that each volume can have.
    fn each<'a, T>(
        &'a self,
        get: impl Fn(&'a Listed) -> Option<T> + 'a,
    ) -> impl Iterator<Item = (Option<&'a String>, T)> {
        self.volumes
            .iter()
            .filter_map(move |(name, listed)| Some((name.as_ref(), get(listed)?)))
    }

    fn has_chapters(&self) -> bool {
        self.volumes.iter().any(|(_, listed)| listed.has_chapters())
    }

    fn warnings(&self) -> Vec<String> {
        let mut warnings = Vec::new();
        for (name, damage) in self.each(|listed| listed.damage.as_deref()) {
            warnings.push(format!("The archive is damaged: {}.", about(name, damage)));
        }
        warnings.extend(self.problems.iter().cloned());
        for (name, unlisted) in self.each(Listed::unlisted) {
            warnings.push(match name {
                Some(name) => format!("“{name}” has {unlisted}."),
                None => format!("The file has {unlisted}."),
            });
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
        let main = self.main();
        let mut facts = Vec::new();
        let mut fact = |label, value: String| {
            if !value.is_empty() {
                facts.push(FormatDetail::new(label, value));
            }
        };
        let volumes: Vec<&str> = self
            .volumes
            .iter()
            .filter_map(|(name, _)| name.as_deref())
            .collect();
        fact("Volumes", volumes.join(", "));
        fact("Original name", plain(&main.name));
        fact(
            "Written by ARJ version",
            main.archiver_version().to_string(),
        );
        fact("Host system", host(main.host()));
        for (label, time) in [
            ("Created", main.time()),
            ("Changed", main.archive_modified()),
        ] {
            fact(label, time_of(main, time).2.unwrap_or_default());
        }
        let methods: BTreeSet<&str> = self.files.iter().filter_map(File::method).collect();
        fact(
            "Methods",
            methods.into_iter().collect::<Vec<_>>().join(", "),
        );
        let encrypted = self.files.iter().filter(|file| file.is_encrypted()).count();
        if encrypted > 0 {
            fact("Encrypted files", encrypted.to_string());
            fact("Encryption version", main.encryption_version().to_string());
        }
        if main.last_chapter() != 0 {
            fact("Last chapter", main.last_chapter().to_string());
        }
        for (name, length) in self.each(Listed::security_envelope) {
            fact(
                "ARJ security envelope",
                about(name, &format!("{length} bytes, not checked")),
            );
        }
        let labels = |labels: fn(&Listed) -> &Vec<Vec<u8>>| -> Vec<String> {
            let all = self.volumes.iter().flat_map(|(_, listed)| labels(listed));
            all.map(|name| plain(name)).collect()
        };
        for (label, names) in [
            ("Volume labels", labels(|listed| &listed.volume_labels)),
            ("Chapters", labels(|listed| &listed.chapter_labels)),
        ] {
            if !names.is_empty() {
                facts.push(FormatDetail::list(label, names));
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
    let (size, packed, crc) = (file.size(), file.packed(), file.crc());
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
        crc32: crc,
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
            .refusal()
            .iter()
            .map(|reason| format!("Not read: {reason}."))
            .collect(),
        container: EntryFacts {
            // The size of a part is not that of the file.
            size: file.is_complete().then_some(size),
            packed_size: Some(packed),
            checksums: (!directory && file.is_complete())
                .then(|| EntryChecksum::crc32(crc))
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
        let stored = file.is_directory() || file.parts.iter().all(|part| part.method == 0);
        Some(Costs {
            size: file.is_complete().then(|| file.size()),
            packed: file.packed(),
            memory: if stored { 0 } else { (WINDOW + CHUNK) as u64 },
            before: 0,
        })
    }

    fn is_directory(&self, id: EntryId) -> bool {
        self.file(id).is_some_and(File::is_directory)
    }

    fn refusal(&self, id: EntryId) -> Option<&str> {
        self.file(id)?.refusal()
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
        for part in &file.parts {
            reader.seek(SeekFrom::Start(part.at))?;
            Self::unpack(part, reader, output)?;
        }
        Ok(())
    }

    fn protection(&self, id: EntryId) -> Protection {
        match self.file(id) {
            Some(file) if file.is_encrypted() && file.refusal().is_none() => Protection::Encrypted,
            _ => Protection::None,
        }
    }

    /// ARJ garbles the packed data: each byte of the password, plus one byte
    /// that the header has, is combined with it by XOR. Each part of a file
    /// starts with the first byte of the password.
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
        for part in &file.parts {
            reader.seek(SeekFrom::Start(part.at))?;
            if !part.garbled {
                Self::unpack(part, reader, output)?;
                continue;
            }
            let key = password
                .expose()
                .iter()
                .map(|byte| byte.wrapping_add(part.password_modifier))
                .collect::<Vec<_>>();
            Self::unpack(part, &mut Xor::new(reader, Zeroizing::new(key)), output)?;
        }
        Ok(())
    }

    fn properties(&self, entry: Option<EntryId>) -> ProviderMetadataProperties {
        let file = entry.and_then(|id| self.file(id));
        let (decoded_comment, comment_encoding) =
            comment(&file.map_or(self.main(), |file| &file.body).comment);
        let format_details = match file {
            None => self.facts(),
            Some(file) => details(file),
        };
        ProviderMetadataProperties {
            header_encrypted: entry.is_none().then_some(false),
            volume_count: entry
                .is_none()
                .then(|| u32::try_from(self.volumes.len()).unwrap_or(u32::MAX)),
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
        let damage = self
            .each(|listed| listed.damage.as_deref())
            .map(|(name, damage)| about(name, damage));
        // The last one says what the others mean for the list.
        let problems = self.problems.iter().rev().skip(1).rev();
        let all: Vec<String> = damage
            .chain(problems.map(|problem| problem.trim_end_matches('.').to_owned()))
            .collect();
        (!all.is_empty()).then(|| all.join("; "))
    }

    fn unlisted(&self) -> Option<String> {
        let all: Vec<String> = self
            .each(Listed::unlisted)
            .map(|(name, unlisted)| about(name, &unlisted))
            .collect();
        (!all.is_empty()).then(|| all.join("; "))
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
    let volumes: Vec<&str> = file
        .parts
        .iter()
        .filter_map(|part| part.volume.as_deref())
        .collect();
    detail("Volumes", volumes.join(", "));
    if file.extended > 0 {
        detail("Extended headers", format!("{}, not read", file.extended));
    }
    details
}

/// Open the archive in `source`, or the set that it is a volume of. `name` is
/// that of the file, in which the archive starts at `start`.
#[allow(clippy::too_many_arguments)]
pub(super) fn open(
    (source, start): Placed,
    name: &str,
    mut beside: Beside<'_>,
    meter: &ReadMeter,
    policy: &FilenamePolicy,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    password: Option<&ArchivePassword>,
    progress: &OpenProgressSink,
) -> Result<OpenedArchive, ArchiveError> {
    cancel.check()?;
    let mut opening = Opening {
        meter,
        limits,
        cancel,
        progress,
        records: 0,
        metadata: 0,
        bytes_read: 0,
        volume: 0,
        volumes: None,
    };
    let listed = opening.list(&source)?;
    let (source, archive) = match listed.place(name) {
        None => (source, Archive::one(listed)),
        Some(place) => {
            let selected = Arc::clone(&source);
            let set = Set::read(place, name, listed, source, &mut beside, &mut opening)?;
            let joined = set.join()?;
            // With nothing to show, a missing volume can still be asked for.
            if let Some(missing) = joined.missing
                && beside.asks()
                && !joined.files.iter().any(File::is_complete)
            {
                return Err(missing);
            }
            let mut source = SetSource::new(&selected)?;
            for volume in joined.sources {
                source.push(volume)?;
            }
            let volumes = joined.volumes.into_iter();
            let archive = Archive {
                files: joined.files,
                volumes: volumes.map(|(name, listed)| (Some(name), listed)).collect(),
                problems: joined.warnings,
            };
            (Arc::new(source) as Arc<dyn ReadSource>, archive)
        }
    };
    let metadata_revision = match archive.volumes.as_slice() {
        [(None, listed)] => hex(&listed.revision),
        volumes => {
            let mut hash = Sha256::new();
            hash.update(b"ArcForge ARJ set v1");
            for (name, listed) in volumes {
                let name = name.as_deref().unwrap_or_default();
                hash.update((name.len() as u64).to_le_bytes());
                hash.update(name);
                hash.update(listed.revision);
            }
            format!("{:x}", hash.finalize())
        }
    };
    let entries = entries(&archive, policy, cancel, progress)?;
    source.check_unchanged()?;
    let uncompressed_size = entries
        .iter()
        .fold(0_u64, |sum, entry| sum.saturating_add(entry.size));
    let contents = ArchiveContents {
        entries,
        compressed_size: source.len(),
        uncompressed_size,
        comment_hex: hex(&archive.main().comment),
        warnings: archive.warnings(),
    };
    Ok(OpenedArchive {
        format: FORMAT.into(),
        metadata_revision,
        contents,
        disabled: Vec::new(),
        session: Arc::new(
            MemberSession::new(source, archive, opening.bytes_read)
                .with_password(password)
                .after_program(start),
        ),
    })
}
