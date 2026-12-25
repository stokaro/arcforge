//! The files of an ACE archive: read from their headers when it opens,
//! decoded one at a time later. A file of a solid archive needs the ones
//! before it, which are decoded and dropped.

use std::collections::BTreeSet;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::Arc;

use sha2::{Digest, Sha256};

use super::blocks::{self, BLOCKED, STORED};
use super::cipher::Decrypt;
use super::format::{self, Entry, Headers, Kind, Main, Next};
use super::lz77::{DICTIONARY, Dictionary};
use super::picture::LONGEST_ROW;
use super::{FORMAT, METHODS, invalid};
use crate::archive::derived::dos_time;
use crate::archive::members::keys::Protection;
use crate::archive::members::volumes::{Scheme, Set, SetName, SplitFile, Volume, VolumeReader};
use crate::archive::members::{
    CHUNK, Costs, Decoded, MemberFormat, MemberSession, comment, entries, hex,
};
use crate::archive::provider::BudgetReader;
use crate::archive::registry::{ArchiveContents, OpenedArchive};
use crate::archive::self_extracting::{self, Format, Placed};
use crate::archive::source::{Beside, ReadMeter, ReadSource, SetSource, group_digits};
use crate::archive::tar::part;
use crate::archive::{
    ArchiveEntry, ArchiveError, ArchiveLimits, ArchivePassword, CancellationToken, EntryChecksum,
    EntryFacts, EntryId, EntryKind, FilenamePolicy, FormatDetail, ModifiedTime, OpenPhase,
    OpenProgress, OpenProgressSink, ProviderMetadataProperties,
};

pub(in crate::archive) const NAMES: Scheme = Scheme {
    archive: "ace",
    letter: 'c',
    program_letter: 'c',
    second: 0,
};

/// What one volume has of the packed data of a file, or all of it.
#[derive(Clone, Debug)]
struct Part {
    at: u64,
    packed: u64,
    /// The volume it is in, when the archive has several.
    volume: Option<String>,
}

#[derive(Debug)]
struct File {
    at: u64,
    /// The header of its first part.
    header: Entry,
    /// The CRC-32 of the whole file, which its last part has.
    crc: u32,
    parts: Vec<Part>,
    /// Whether the last part is not the end of the file.
    goes_on: bool,
    /// Why ArcForge does not read it.
    refusal: Option<String>,
    /// Which part of a split file was not found.
    start_missing: Option<String>,
    end_missing: Option<String>,
    /// The first of the files that must be decoded before this one, and
    /// their size.
    first: usize,
    before: u64,
    /// Whether one of them, or the file itself, has a password.
    protected: bool,
    /// Whether one of them, or the file itself, can have a picture, which
    /// needs memory for its rows.
    blocked: bool,
}

impl File {
    /// Whether it has data that a later file of a solid archive can need.
    fn has_data(&self) -> bool {
        !self.header.is_directory() && self.header.size > 0
    }

    /// ACE gives an empty file the CRC-32 of no bytes and no packed data.
    fn check_empty(&self) -> Result<(), ArchiveError> {
        if self.header.is_directory() {
            Ok(())
        } else if self.packed() > 0 {
            Err(invalid("a file with data has the size 0"))
        } else if self.crc != format::crc32(b"") {
            Err(invalid("a file does not match its CRC-32"))
        } else {
            Ok(())
        }
    }

    fn method(&self) -> Option<&'static str> {
        (!self.header.is_directory())
            .then(|| METHODS.get(usize::from(self.header.method)).copied())
            .flatten()
    }

    fn packed(&self) -> u64 {
        self.parts.iter().map(|part| part.packed).sum()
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
}

impl SplitFile for File {
    fn shown(&self) -> String {
        plain(&self.header.name)
    }

    fn continues(&self) -> bool {
        self.header.continues()
    }

    fn goes_on(&self) -> bool {
        self.goes_on
    }

    fn goes_on_in(&self, next: &Self) -> bool {
        self.goes_on
            && next.header.continues()
            && self.header.name == next.header.name
            && self.header.size == next.header.size
            && self.header.time == next.header.time
            && self.header.method == next.header.method
    }

    fn append(&mut self, next: Self) {
        self.parts.extend(next.parts);
        self.crc = next.crc;
        self.goes_on = next.goes_on;
        self.end_missing = None;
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

/// The packed data of a file, which can be in several volumes.
struct PartReader<'a> {
    reader: &'a mut BudgetReader,
    parts: std::slice::Iter<'a, Part>,
    left: u64,
}

impl Read for PartReader<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        while self.left == 0 {
            let Some(part) = self.parts.next() else {
                return Ok(0);
            };
            self.reader.seek(SeekFrom::Start(part.at))?;
            self.left = part.packed;
        }
        let count = usize::try_from(self.left).map_or(buffer.len(), |left| left.min(buffer.len()));
        let count = self.reader.read(&mut buffer[..count])?;
        self.left -= count as u64;
        Ok(count)
    }
}

/// What one file of an archive says: all of it, or one volume.
#[derive(Debug)]
struct Listed {
    main: Main,
    files: Vec<File>,
    /// The size of the data to repair the archive with.
    recovery: Option<u64>,
    /// Records of a kind that is not known.
    records: u64,
    /// Where the archive ends, and how many bytes come after it.
    after: Option<(u64, u64)>,
    damage: Option<String>,
    revision: [u8; 32],
}

/// The archive, whose files can be in several volumes.
#[derive(Debug)]
struct Archive {
    files: Vec<File>,
    /// What each volume says, with its name when the archive has several.
    /// There is at least one.
    volumes: Vec<(Option<String>, Listed)>,
    /// What is wrong with other volumes of the set.
    problems: Vec<String>,
}

/// What decoding one file leaves for the next one of the same pass.
#[derive(Default)]
pub(super) struct State {
    dictionary: Dictionary,
    /// The file that the dictionary is for.
    next: Option<usize>,
    /// The first file since the start of the dictionary whose data is not
    /// known.
    unknown: Option<usize>,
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
            Format::Ace,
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
        hash.update(b"ArcForge ACE v1");
        hash.update(length.to_le_bytes());
        let mut headers = Headers::new(reader, hash);
        let (main, mut at) = match headers.read(0)? {
            Next::Header(Kind::Main(main), end) => (main, end),
            Next::Header(..) | Next::End | Next::Filler => {
                return Err(invalid("it has no main header"));
            }
            Next::Damaged(problem) => return Err(invalid(format!("the main header {problem}"))),
        };
        let mut listed = Listed {
            main,
            files: Vec::new(),
            recovery: None,
            records: 0,
            after: None,
            damage: None,
            revision: [0; 32],
        };
        loop {
            let (kind, data_at) = match headers.read(at)? {
                Next::Header(kind, end) => (kind, end),
                Next::End => break,
                Next::Filler => {
                    listed.after = Some((at, length - at));
                    if self.records == 0 {
                        listed.damage = Some("nothing but padding follows the main header".into());
                    }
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
                return Err(ArchiveError::LimitExceeded("ACE entry count".into()));
            }
            let packed = kind.packed();
            let next = data_at.checked_add(packed).filter(|&next| next <= length);
            match kind {
                Kind::Main(_) => {
                    listed.damage = Some(format!(
                        "a second archive starts at byte {at}, and nothing from there on is listed"
                    ));
                    break;
                }
                Kind::Other { .. } if next.is_none() => {
                    listed.damage = Some(format!(
                        "the record at byte {at} goes on past the end of the archive"
                    ));
                    break;
                }
                Kind::Other {
                    kind: 2 | 4 | 5, ..
                } => {
                    *listed.recovery.get_or_insert(0) += packed;
                }
                Kind::Other { .. } => listed.records += 1,
                Kind::File(header) => {
                    self.metadata += 240 + (header.name.len() + header.comment.packed.len()) as u64;
                    if self.metadata > self.limits.max_metadata_bytes {
                        return Err(ArchiveError::LimitExceeded("ACE header bytes".into()));
                    }
                    if next.is_none() {
                        listed.damage = Some(format!(
                            "the data of “{}” at byte {data_at} goes on past the end of the archive, and nothing from there on is listed",
                            plain(&header.name)
                        ));
                        break;
                    }
                    listed.files.push(File {
                        at,
                        crc: header.crc,
                        parts: vec![Part {
                            at: data_at,
                            packed,
                            volume: None,
                        }],
                        goes_on: header.goes_on(),
                        refusal: refusal(&header),
                        start_missing: None,
                        end_missing: None,
                        first: 0,
                        before: 0,
                        protected: false,
                        blocked: false,
                        header,
                    });
                }
            }
            at = next.unwrap_or(length);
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

/// Why ArcForge does not read a file.
fn refusal(header: &Entry) -> Option<String> {
    (!header.is_directory() && usize::from(header.method) >= METHODS.len()).then(|| {
        format!(
            "the file uses ACE method {}, and ArcForge reads methods 0 to 2",
            header.method
        )
    })
}

impl Volume for Listed {
    type File = File;

    fn files(&mut self) -> &mut Vec<File> {
        &mut self.files
    }

    fn is_damaged(&self) -> bool {
        self.damage.is_some()
    }

    /// The last volume does not say that it is.
    fn more(&self) -> Option<bool> {
        self.files.last().filter(|file| file.goes_on).map(|_| true)
    }

    fn is_not(&self, number: u32) -> Option<String> {
        if !self.main.is_volume() {
            Some("it is an archive of its own".into())
        } else if self.main.volume != number as u8 {
            Some(format!(
                "it says that it is number {} of its set",
                u32::from(self.main.volume) + 1
            ))
        } else {
            None
        }
    }
}

impl Listed {
    /// The set that the file `name` is a volume of, and its number. `None`
    /// for an archive in one file.
    fn place(&self, name: &str) -> Option<(SetName, u32)> {
        let split = |file: &File| file.goes_on() || file.continues();
        if !self.main.is_volume() && !self.files.iter().any(split) {
            return None;
        }
        let named = SetName::parse(&NAMES, name);
        Some(
            named
                .filter(|&(_, number)| self.is_not(number).is_none())
                .unwrap_or_else(|| (SetName::of_other(&NAMES, name), self.main.volume.into())),
        )
    }

    fn unlisted(&self) -> Option<String> {
        let (at, count) = self.after?;
        Some(format!(
            "{count} bytes after the archive ends at {at}, which are no part of it"
        ))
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
    fn new(
        mut files: Vec<File>,
        volumes: Vec<(Option<String>, Listed)>,
        problems: Vec<String>,
    ) -> Self {
        let solid = volumes.iter().any(|(_, listed)| listed.main.is_solid());
        // The file with data before the one that is looked at.
        let mut last: Option<usize> = None;
        for at in 0..files.len() {
            let (first, before, protected, blocked) = match last {
                Some(last) if files[at].has_data() && (solid || files[at].header.is_solid()) => {
                    let last = &files[last];
                    let before = last.before.saturating_add(last.header.size);
                    (last.first, before, last.protected, last.blocked)
                }
                _ => (at, 0, false, false),
            };
            let file = &mut files[at];
            file.first = first;
            file.before = before;
            file.protected = protected || file.header.has_password() && file.has_data();
            file.blocked = blocked || file.header.method == BLOCKED;
            if file.has_data() {
                last = Some(at);
            }
        }
        Self {
            files,
            volumes,
            problems,
        }
    }

    fn main(&self) -> &Main {
        &self.volumes[0].1.main
    }

    fn file(&self, id: EntryId) -> Option<&File> {
        usize::try_from(id).ok().and_then(|id| self.files.get(id))
    }

    /// Decode one file after what the dictionary has.
    fn unpack(
        file: &File,
        password: Option<&ArchivePassword>,
        dictionary: &mut Dictionary,
        reader: &mut BudgetReader,
        output: &mut dyn FnMut(&[u8]) -> Result<(), ArchiveError>,
    ) -> Result<(), ArchiveError> {
        let mut packed = PartReader {
            reader,
            parts: file.parts.iter(),
            left: 0,
        };
        let mut crc = crc32fast::Hasher::new();
        let mut sink = |bytes: &[u8]| {
            crc.update(bytes);
            output(bytes)
        };
        let (method, size) = (file.header.method, file.header.size);
        match password.filter(|_| file.header.has_password()) {
            Some(password) => {
                let mut packed = Decrypt::new(&mut packed, password.expose());
                blocks::unpack(method, &mut packed, size, dictionary, &mut sink)?;
            }
            None => blocks::unpack(method, &mut packed, size, dictionary, &mut sink)?,
        }
        if crc.finalize() != !file.crc {
            return Err(invalid("a file does not match its CRC-32"));
        }
        Ok(())
    }

    /// Decode a file, after the ones before it that it needs.
    fn read(
        &self,
        id: EntryId,
        password: Option<&ArchivePassword>,
        state: &mut State,
        reader: &mut BudgetReader,
        output: &mut dyn Decoded,
    ) -> Result<(), ArchiveError> {
        let file = self.file(id).ok_or(ArchiveError::EntryNotFound(id))?;
        reader.check()?;
        if !file.has_data() {
            return file.check_empty();
        }
        let wanted = id as usize;
        // Where the dictionary is for a file after the first one that this
        // needs, the ones before that are in it.
        let from = match state.next.take() {
            Some(next) if (file.first + 1..=wanted).contains(&next) => next,
            _ => {
                state.dictionary.clear();
                state.unknown = None;
                file.first
            }
        };
        for (at, file) in self.files[from..=wanted].iter().enumerate() {
            let at = from + at;
            if !file.has_data() {
                continue;
            }
            let end = state.dictionary.given.saturating_add(file.header.size);
            let result = if at < wanted && file.refusal().is_some() {
                Err(invalid("a file before it is not read"))
            } else {
                Self::unpack(
                    file,
                    password,
                    &mut state.dictionary,
                    reader,
                    &mut |bytes| {
                        if at == wanted {
                            output.take(bytes)
                        } else {
                            output.pass(bytes.len() as u64)
                        }
                    },
                )
            };
            match result {
                Ok(()) => {}
                // The files after it can still be right: their checksums say
                // so.
                Err(ArchiveError::InvalidArchive(problem)) => {
                    let missing = end.saturating_sub(state.dictionary.given);
                    state.dictionary.extend_unknown(missing);
                    let unknown = *state.unknown.get_or_insert(at);
                    if at == wanted {
                        state.next = Some(at + 1);
                        return Err(ArchiveError::InvalidArchive(if unknown < at {
                            format!(
                                "{problem}. The archive is solid, and “{}” before this file cannot be read",
                                self.files[unknown].shown()
                            )
                        } else {
                            problem
                        }));
                    }
                }
                Err(error) => return Err(error),
            }
        }
        state.next = Some(wanted + 1);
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
        if self.main().comment.text().is_err() {
            warnings.push("The comment of the archive is damaged and is not shown.".into());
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
        fact("Needs ACE version", version(main.needs_version));
        fact("Written by ACE version", version(main.version));
        fact("Host system", host(main.host));
        fact("Created", time_of(main.time).1.unwrap_or_default());
        fact("Note", plain(&main.note));
        let methods: BTreeSet<&str> = self.files.iter().filter_map(File::method).collect();
        fact(
            "Methods",
            methods.into_iter().collect::<Vec<_>>().join(", "),
        );
        if main.is_solid() {
            fact("Solid", "Yes".into());
        }
        if main.is_locked() {
            fact("Locked", "Yes".into());
        }
        let encrypted = self.files.iter().filter(|file| file.header.has_password());
        match encrypted.count() {
            0 => {}
            count => fact("Encrypted files", count.to_string()),
        }
        let recovery: u64 = self
            .each(|listed| listed.recovery)
            .map(|(_, size)| size)
            .sum();
        if recovery > 0 || main.has_recovery() {
            fact(
                "Recovery record",
                format!("{} bytes, not used", group_digits(recovery)),
            );
        }
        let records: u64 = self.volumes.iter().map(|(_, listed)| listed.records).sum();
        if records > 0 {
            fact("Other records", format!("{records}, not read"));
        }
        fact("Checks", self.checks().join(" "));
        facts
    }
}

/// ACE counts its versions in tenths.
fn version(version: u8) -> String {
    format!("{}.{}", version / 10, version % 10)
}

fn host(host: u8) -> String {
    match host {
        0 => "MS-DOS",
        1 => "OS/2",
        2 => "Windows",
        3 => "Unix",
        4 => "Mac OS",
        5 => "Windows NT",
        6 => "PrimeOS",
        7 => "Apple GS",
        8 => "Atari",
        9 => "VAX VMS",
        10 => "Amiga",
        11 => "NeXT",
        12 => "Linux",
        other => return format!("Number {other}"),
    }
    .into()
}

/// A time field as DOS seconds and as text. Zero is no time.
fn time_of(raw: u32) -> (Option<i64>, Option<String>) {
    if raw == 0 {
        return (None, None);
    }
    dos_time((raw >> 16) as u16, raw as u16)
}

fn attributes(bits: u32) -> String {
    [
        (0x01, "read-only"),
        (0x02, "hidden"),
        (0x04, "system"),
        (0x20, "archive"),
        (0x800, "compressed"),
        (0x4000, "encrypted"),
    ]
    .iter()
    .filter(|(bit, _)| bits & bit != 0)
    .map(|&(_, name)| name)
    .collect::<Vec<_>>()
    .join(", ")
}

/// What Info shows for a file.
fn details(file: &File) -> Vec<FormatDetail> {
    let header = &file.header;
    let mut details = Vec::new();
    let mut detail = |label, value: String| {
        if !value.is_empty() {
            details.push(FormatDetail::new(label, value));
        }
    };
    if !header.is_directory() {
        detail(
            "Method",
            match header.method {
                0 => "0 (stored)".into(),
                1 => "1 (ACE 1)".into(),
                2 => "2 (ACE 2)".into(),
                other => other.to_string(),
            },
        );
        let level = ["store", "fastest", "fast", "normal", "good", "best"];
        detail(
            "Compression level",
            level
                .get(usize::from(header.quality))
                .map_or_else(|| header.quality.to_string(), |&level| level.into()),
        );
        if header.method != STORED {
            detail(
                "Dictionary",
                format!(
                    "{} KiB",
                    group_digits(u64::from(header.dictionary() / 1024))
                ),
            );
        }
        if file.before > 0 {
            detail(
                "Decoded before it",
                format!("{} bytes of a solid archive", group_digits(file.before)),
            );
        }
    }
    detail("Attributes", attributes(header.attributes));
    let volumes: Vec<&str> = file
        .parts
        .iter()
        .filter_map(|part| part.volume.as_deref())
        .collect();
    detail("Volumes", volumes.join(", "));
    if header.has_security {
        detail("Windows access rights", "Recorded, not restored".into());
    }
    if header.comment.text().is_err() {
        detail("Comment", "Damaged, not shown".into());
    }
    details
}

fn entry(file: &File, id: EntryId, policy: &FilenamePolicy) -> ArchiveEntry {
    let header = &file.header;
    let mut name = part::resolve(&header.name, false, policy.choice_for(id));
    name.separate_backslashes();
    let directory = header.is_directory();
    if directory && !name.display.ends_with('/') {
        name.display.push('/');
    }
    let (dos_seconds, modified) = time_of(header.time);
    let size = if directory { 0 } else { header.size };
    // The usual CRC-32 of the same bytes, which other programs show.
    let crc = !file.crc;
    ArchiveEntry {
        id,
        raw_name_hex: hex(&header.name),
        raw_local_name_hex: hex(&header.name),
        raw_extra_hex: String::new(),
        raw_local_extra_hex: String::new(),
        raw_comment_hex: hex(&header.comment.packed),
        flags: 0,
        local_flags: 0,
        compressed_size: file.packed(),
        size,
        compression_method: 0,
        crc32: crc,
        kind: if directory {
            EntryKind::Directory
        } else {
            EntryKind::File
        },
        unix_mode: None,
        posix_permissions: None,
        is_directory: directory,
        encrypted: header.has_password(),
        local_header_offset: file.at,
        modified,
        modified_time: ModifiedTime {
            utc_seconds: None,
            dos_seconds,
        },
        warnings: file
            .refusal()
            .iter()
            .map(|reason| format!("Not read: {reason}."))
            .collect(),
        container: EntryFacts {
            size: Some(size),
            packed_size: Some(file.packed()),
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
    const NAME: &'static str = "ACE";
    const CHECKSUMS: bool = true;
    const PASSWORDS: bool = true;
    type State = State;

    fn costs(&self, id: EntryId) -> Option<Costs> {
        let file = self.file(id)?;
        if !file.has_data() {
            return Some(Costs {
                size: Some(0),
                packed: 0,
                memory: 0,
                before: 0,
            });
        }
        let rows = if file.blocked {
            2 * u64::from(LONGEST_ROW)
        } else {
            0
        };
        let dictionary = file.before.saturating_add(file.header.size);
        Some(Costs {
            size: Some(file.header.size),
            packed: file.packed(),
            memory: dictionary.min(DICTIONARY as u64) + rows + 4 * CHUNK as u64,
            before: file.before,
        })
    }

    fn is_directory(&self, id: EntryId) -> bool {
        self.file(id).is_some_and(|file| file.header.is_directory())
    }

    fn refusal(&self, id: EntryId) -> Option<&str> {
        self.file(id)?.refusal()
    }

    fn decode(
        &self,
        id: EntryId,
        state: &mut State,
        reader: &mut BudgetReader,
        output: &mut dyn Decoded,
    ) -> Result<(), ArchiveError> {
        self.read(id, None, state, reader, output)
    }

    fn protection(&self, id: EntryId) -> Protection {
        match self.file(id) {
            Some(file) if file.protected && file.refusal().is_none() => Protection::Encrypted,
            _ => Protection::None,
        }
    }

    fn decrypt(
        &self,
        id: EntryId,
        password: &ArchivePassword,
        state: &mut State,
        reader: &mut BudgetReader,
        output: &mut dyn Decoded,
    ) -> Result<(), ArchiveError> {
        self.read(id, Some(password), state, reader, output)
    }

    fn properties(&self, entry: Option<EntryId>) -> ProviderMetadataProperties {
        let file = entry.and_then(|id| self.file(id));
        let packed = file.map_or(&self.main().comment, |file| &file.header.comment);
        // `details` and `warnings` name a damaged one.
        let text = packed.text().unwrap_or_default();
        let (decoded_comment, comment_encoding) = comment(&text);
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
            "Opening compares each header with the 16 bits of its CRC-32 that it has.".into(),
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
    let mut listed = opening.list(&source)?;
    let (source, archive) = match listed.place(name) {
        None => {
            let files = std::mem::take(&mut listed.files);
            (
                source,
                Archive::new(files, vec![(None, listed)], Vec::new()),
            )
        }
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
            let volumes = volumes.map(|(name, listed)| (Some(name), listed)).collect();
            let archive = Archive::new(joined.files, volumes, joined.warnings);
            (Arc::new(source) as Arc<dyn ReadSource>, archive)
        }
    };
    let metadata_revision = match archive.volumes.as_slice() {
        [(None, listed)] => hex(&listed.revision),
        volumes => {
            let mut hash = Sha256::new();
            hash.update(b"ArcForge ACE set v1");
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
        comment_hex: hex(&archive.main().comment.text().unwrap_or_default()),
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

/// Whether the bytes at `at` after a program are the start of an archive.
/// `bytes` are the first of them.
pub(super) fn starts(
    reader: &mut BudgetReader,
    at: u64,
    bytes: &[u8],
) -> Result<bool, ArchiveError> {
    match format::start(bytes) {
        format::Start::Checked => Ok(true),
        format::Start::No => Ok(false),
        // A comment can be longer than what the search holds.
        format::Start::Likely => {
            let left = usize::try_from(reader.len().saturating_sub(at)).unwrap_or(usize::MAX);
            let mut header = vec![0; left.min(format::LONGEST_HEADER)];
            reader.read_at(at, &mut header)?;
            Ok(format::start(&header) == format::Start::Checked)
        }
    }
}
