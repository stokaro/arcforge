//! The files of a game archive. The reader of each format makes a [`Table`]
//! from its index, and the table gives the files out: where their bytes are,
//! how they are packed, and what the archive records of them.

use std::fmt;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::sync::Arc;

use flate2::bufread::{GzDecoder, ZlibDecoder};
use lzma_rust2::LzmaReader;
use md5::{Digest as _, Md5};
use sha2::{Digest, Sha256};

use crate::archive::derived;
use crate::archive::members::fields::{Checked, Masked, Subject, Sum};
use crate::archive::members::{CHUNK, Costs, Decoded, MemberFormat, MemberSession, entries, hex};
use crate::archive::provider::BudgetReader;
use crate::archive::registry::{ArchiveContents, OpenedArchive};
use crate::archive::source::{Beside, ReadMeter, ReadSource, SetSource, SourceWindow};
use crate::archive::stream::{lzma_lc_lp, lzma_memory};
use crate::archive::tar::part;
use crate::archive::{
    ArchiveEntry, ArchiveError, ArchiveLimits, CancellationToken, EntryChecksum, EntryId,
    FilenamePolicy, FormatDetail, ModifiedTime, OpenPhase, OpenProgress, OpenProgressSink,
    ProviderMetadataProperties,
};

/// Longer than any path that a game uses. A folder is recorded once for many
/// files, so an endless one would make a small index large.
pub(super) const MAX_NAME: usize = 1024;

/// Bytes of the source.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct Span {
    pub at: u64,
    pub length: u64,
}

impl Span {
    pub fn new(at: u64, length: u64) -> Self {
        Self { at, length }
    }

    pub fn end(self) -> Option<u64> {
        self.at.checked_add(self.length)
    }

    /// `length` bytes from `at` of this span. `None` when it has fewer.
    pub fn part(self, at: u64, length: u64) -> Option<Self> {
        let end = at.checked_add(length)?;
        (end <= self.length).then(|| Self::new(self.at + at, length))
    }
}

/// How the bytes of a file are packed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Codec {
    Stored,
    /// Stored, with every byte changed with this one.
    Masked(u8),
    /// A gzip stream with every byte changed with this one.
    MaskedGzip(u8),
    /// Raw LZMA data: the byte with the properties, and the window.
    Lzma {
        properties: u8,
        window: u32,
    },
    /// The packing of Homeworld.
    Lzss,
    Zlib,
    /// One that ArcForge does not read, with the ID that is shown for it.
    Unread(&'static str),
}

impl Codec {
    /// The support record ID.
    fn id(self) -> &'static str {
        match self {
            Self::Stored | Self::Masked(_) => super::STORED,
            Self::MaskedGzip(_) => super::DEFLATE,
            Self::Lzma { .. } => super::LZMA,
            Self::Lzss => super::LZSS,
            Self::Zlib => super::ZLIB,
            Self::Unread(id) => id,
        }
    }

    /// The memory that its decoder holds.
    fn memory(self) -> u64 {
        match self {
            Self::Stored | Self::Masked(_) | Self::Unread(_) => 0,
            Self::Lzma { properties, window } => lzma_memory(window.into(), lzma_lc_lp(properties)),
            // A window, and a buffer for the packed data.
            Self::Lzss | Self::Zlib | Self::MaskedGzip(_) => 64 * 1024 + CHUNK as u64,
        }
    }
}

/// Why a file cannot be given out.
#[derive(Clone, Debug)]
pub(super) enum Problem {
    /// ArcForge does not read it, or a file that it needs is missing.
    Unread(Arc<str>),
    /// The index does not fit the data.
    Damaged(Arc<str>),
}

#[derive(Debug)]
pub(super) struct Member {
    /// The path as it is recorded.
    pub name: Vec<u8>,
    pub directory: bool,
    pub size: u64,
    /// Bytes that are kept apart from the others and come first.
    pub head: Span,
    pub body: Span,
    pub codec: Codec,
    pub sum: Sum,
    /// When it was changed, in seconds since 1970.
    pub seconds: Option<i64>,
    /// What Info shows of it besides where its data is.
    pub details: Vec<FormatDetail>,
    pub problem: Option<Problem>,
}

impl Member {
    /// An empty file at `name` that is stored and has no checksum.
    pub fn file(name: Vec<u8>) -> Self {
        Self {
            name,
            directory: false,
            size: 0,
            head: Span::default(),
            body: Span::default(),
            codec: Codec::Stored,
            sum: Sum::None,
            seconds: None,
            details: Vec::new(),
            problem: None,
        }
    }
}

/// Checksums of an archive besides those of its files.
pub(super) trait Rest: fmt::Debug + Send + Sync {
    /// Compare them, and say what does not match. `read` is told how many
    /// bytes were read for this so far.
    fn verify(
        &self,
        table: &Table,
        reader: &mut BudgetReader,
        read: &mut dyn FnMut(u64),
    ) -> Result<Option<String>, ArchiveError>;
}

#[derive(Debug)]
pub(super) struct Table {
    pub format: &'static str,
    pub subject: Subject,
    pub members: Vec<Member>,
    /// What Info shows of the archive.
    pub details: Vec<FormatDetail>,
    /// What a Test compares, in sentences.
    pub checks: Vec<String>,
    /// Where the list ends early, or what else does not match.
    pub damage: Option<String>,
    /// What the archive has and the list does not.
    pub unlisted: Option<String>,
    pub warnings: Vec<String>,
    pub rest: Option<Box<dyn Rest>>,
    /// The names of the files in `set`, in the same order.
    pub files: Vec<String>,
    /// The files of an archive that has several.
    pub set: Option<Arc<SetSource>>,
    /// Whether those are parts of one archive.
    pub volumes: bool,
}

impl Table {
    pub fn new(format: &'static str, subject: Subject) -> Self {
        Self {
            format,
            subject,
            members: Vec::new(),
            details: Vec::new(),
            checks: Vec::new(),
            damage: None,
            unlisted: None,
            warnings: Vec::new(),
            rest: None,
            files: Vec::new(),
            set: None,
            volumes: true,
        }
    }

    fn member(&self, id: EntryId) -> Option<&Member> {
        self.members.get(usize::try_from(id).ok()?)
    }

    /// Where a byte of the source is, for messages.
    pub fn place(&self, at: u64) -> String {
        match self.set.as_ref().map(|set| set.locate(at)) {
            Some((file, within)) => match self.files.get(file) {
                Some(name) => format!("byte {within} of “{name}”"),
                None => format!("byte {within}"),
            },
            None => format!("byte {at}"),
        }
    }
}

impl MemberFormat for Table {
    const NAME: &'static str = "game archive";
    const CHECKSUMS: bool = true;
    type State = ();

    fn costs(&self, id: EntryId) -> Option<Costs> {
        let member = self.member(id)?;
        Some(Costs {
            size: Some(member.size),
            packed: member.head.length.saturating_add(member.body.length),
            memory: member.codec.memory() + CHUNK as u64,
            before: 0,
        })
    }

    fn is_directory(&self, id: EntryId) -> bool {
        self.member(id).is_some_and(|member| member.directory)
    }

    fn refusal(&self, id: EntryId) -> Option<&str> {
        match &self.member(id)?.problem {
            Some(Problem::Unread(reason)) => Some(reason),
            _ => None,
        }
    }

    fn checked(&self, id: EntryId) -> bool {
        self.member(id)
            .is_some_and(|member| member.directory || member.sum != Sum::None)
    }

    fn window(&self, id: EntryId) -> Option<SourceWindow> {
        let member = self.member(id)?;
        let plain = !member.directory
            && member.problem.is_none()
            && member.codec == Codec::Stored
            && member.sum == Sum::None
            && member.head.length == 0
            && member.body.length > 0
            && self.set.is_none();
        plain.then(|| SourceWindow::new(member.body.at, member.body.length).ok())?
    }

    fn decode(
        &self,
        id: EntryId,
        (): &mut (),
        reader: &mut BudgetReader,
        output: &mut dyn Decoded,
    ) -> Result<(), ArchiveError> {
        let member = self.member(id).ok_or(ArchiveError::EntryNotFound(id))?;
        reader.check()?;
        match &member.problem {
            None => {}
            Some(Problem::Unread(reason)) => {
                return Err(ArchiveError::Unsupported(reason.to_string()));
            }
            Some(Problem::Damaged(reason)) => return Err(self.subject.invalid(reason)),
        }
        if member.directory {
            return Ok(());
        }
        let mut output = Checked::new(output, member.size, member.sum, self.subject);
        for span in [member.head, member.body] {
            if span.length == 0 {
                continue;
            }
            reader.seek(SeekFrom::Start(span.at))?;
            let mut packed = (&mut *reader).take(span.length);
            match member.codec {
                Codec::Stored => output.copy(&mut packed)?,
                Codec::Masked(mask) => output.copy(&mut Masked::new(packed, mask))?,
                Codec::MaskedGzip(mask) => {
                    let packed = BufReader::with_capacity(CHUNK, Masked::new(packed, mask));
                    output.copy(&mut GzDecoder::new(packed))?;
                }
                Codec::Lzma { properties, window } => {
                    let packed = BufReader::with_capacity(CHUNK, packed);
                    let mut decoder =
                        LzmaReader::new_with_props(packed, member.size, properties, window, None)
                            .map_err(|error| output.damaged(error))?;
                    decoder.set_relaxed_end_condition(false);
                    output.copy(&mut decoder)?;
                }
                Codec::Lzss => {
                    let unpacked = super::homeworld::unpack(packed, member.size, &mut |bytes| {
                        output.take(bytes)
                    });
                    unpacked.map_err(|error| output.damaged(error))?;
                }
                Codec::Zlib => {
                    let packed = BufReader::with_capacity(CHUNK, packed);
                    output.copy(&mut ZlibDecoder::new(packed))?;
                }
                Codec::Unread(id) => {
                    return Err(ArchiveError::Unsupported(format!(
                        "ArcForge does not read files that are packed with {id}"
                    )));
                }
            }
        }
        output.finish()
    }

    fn check_source(&self, id: EntryId, source: &dyn ReadSource) -> Result<(), ArchiveError> {
        let (Some(set), Some(member)) = (&self.set, self.member(id)) else {
            return source.check_unchanged();
        };
        for span in [member.head, member.body] {
            if span.length > 0 {
                set.check_file_at(span.at)?;
            }
        }
        Ok(())
    }

    fn verify_rest(
        &self,
        reader: &mut BudgetReader,
        read: &mut dyn FnMut(u64),
    ) -> Result<Option<String>, ArchiveError> {
        match &self.rest {
            Some(rest) => rest.verify(self, reader, read),
            None => Ok(None),
        }
    }

    fn properties(&self, entry: Option<EntryId>) -> ProviderMetadataProperties {
        let mut details = Vec::new();
        match entry {
            None => {
                details.extend(self.details.iter().cloned());
                details.push(FormatDetail::new("Checks", self.checks.join(" ")));
            }
            Some(id) => {
                if let Some(member) = self.member(id) {
                    details.extend(member.details.iter().cloned());
                    if member.head.length > 0 {
                        details.push(FormatDetail::new(
                            "Bytes kept in the list of files",
                            member.head.length.to_string(),
                        ));
                    }
                    if member.body.length > 0 && member.problem.is_none() {
                        details.push(FormatDetail::new(
                            "Data starts at",
                            self.place(member.body.at),
                        ));
                    }
                }
            }
        }
        let volumes = if self.volumes { self.files.len() } else { 1 };
        ProviderMetadataProperties {
            header_encrypted: entry.is_none().then_some(false),
            volume_count: entry
                .is_none()
                .then(|| u32::try_from(volumes.max(1)).unwrap_or(u32::MAX)),
            decoded_comment: None,
            comment_encoding: None,
            format_details: details,
        }
    }

    fn checks(&self) -> Vec<String> {
        self.checks.clone()
    }

    fn count(&self) -> usize {
        self.members.len()
    }

    fn entry(&self, id: EntryId, policy: &FilenamePolicy) -> Option<ArchiveEntry> {
        let member = self.member(id)?;
        let mut entry = derived::entry(
            id,
            String::new(),
            hex(&member.name),
            member.size,
            member.directory,
            member.body.at,
        );
        entry.name = part::resolve(&member.name, false, policy.choice_for(id));
        // These games are Windows programs, where both are separators.
        entry.name.separate_backslashes();
        if member.directory {
            let path = entry.name.display.trim_end_matches('/').len();
            entry.name.display.truncate(path);
            entry.name.display.push('/');
            entry.container.codec = None;
        } else {
            let packed = member.head.length.saturating_add(member.body.length);
            entry.compressed_size = packed;
            entry.container.packed_size = Some(packed);
            entry.container.codec = Some(member.codec.id().into());
        }
        match member.sum {
            Sum::None => {}
            Sum::Crc32(crc32) => {
                entry.crc32 = crc32;
                entry.container.checksums = vec![EntryChecksum::crc32(crc32)];
            }
            Sum::Md5(md5) => entry.container.checksums = vec![EntryChecksum::md5(&md5)],
        }
        if let Some(seconds) = member.seconds {
            entry.modified = part::utc_text(seconds);
            entry.modified_time = ModifiedTime {
                utc_seconds: Some(seconds),
                dos_seconds: None,
            };
        }
        if let Some(Problem::Unread(reason) | Problem::Damaged(reason)) = &member.problem {
            entry
                .warnings
                .push(format!("ArcForge cannot read this file: {reason}."));
        }
        Some(entry)
    }

    fn damage(&self) -> Option<String> {
        self.damage.clone()
    }

    fn unlisted(&self) -> Option<String> {
        self.unlisted.clone()
    }
}

/// The MD5 of `salt` and the bytes of `span`. `done` is told of each piece.
pub(super) fn digest(
    reader: &mut BudgetReader,
    salt: &[u8],
    span: Span,
    done: &mut dyn FnMut(u64),
) -> Result<[u8; 16], ArchiveError> {
    let mut hash = Md5::new();
    hash.update(salt);
    let mut chunk = vec![0; CHUNK];
    let mut left = span.length;
    reader.seek(SeekFrom::Start(span.at))?;
    while left > 0 {
        let count = usize::try_from(left).map_or(CHUNK, |left| left.min(CHUNK));
        reader.read_exact(&mut chunk[..count])?;
        hash.update(&chunk[..count]);
        left -= count as u64;
        done(count as u64);
    }
    Ok(hash.finalize().into())
}

/// What bounds the reading of an index.
pub(super) struct Index<'a> {
    pub limits: &'a ArchiveLimits,
    pub cancel: &'a CancellationToken,
}

impl Index<'_> {
    /// Check a list that takes `bytes` of the file and has `count` files.
    pub fn allow(&self, count: u64, bytes: u64) -> Result<(), ArchiveError> {
        if count > self.limits.max_entries {
            return Err(ArchiveError::LimitExceeded(
                "game archive entry count".into(),
            ));
        }
        if bytes > self.limits.max_metadata_bytes {
            return Err(ArchiveError::LimitExceeded(
                "game archive list bytes".into(),
            ));
        }
        Ok(())
    }
}

/// What the readers of the formats need to open a file.
pub(super) struct Opening<'a> {
    pub selected: Arc<dyn ReadSource>,
    /// The name of the file, without its folder.
    pub name: &'a str,
    pub beside: Beside<'a>,
    pub meter: &'a ReadMeter,
    /// What the meter had when the open began.
    pub before: u64,
    pub policy: &'a FilenamePolicy,
    pub limits: &'a ArchiveLimits,
    pub cancel: &'a CancellationToken,
    pub progress: &'a OpenProgressSink,
}

impl Opening<'_> {
    pub fn reader(&self, source: &Arc<dyn ReadSource>) -> BudgetReader {
        BudgetReader::over_source(
            Arc::clone(source),
            Some(self.meter.clone()),
            self.limits,
            self.cancel,
        )
    }

    pub fn report(&self, done: u64, total: u64) {
        self.progress
            .report(OpenProgress::bytes(OpenPhase::Reading, done, Some(total)));
    }

    pub fn index(&self) -> Index<'_> {
        Index {
            limits: self.limits,
            cancel: self.cancel,
        }
    }

    /// Check a list that takes `bytes` of the file and has `count` files.
    pub fn allow(&self, count: u64, bytes: u64) -> Result<(), ArchiveError> {
        self.index().allow(count, bytes)
    }

    pub fn finish(self, mut table: Table) -> Result<OpenedArchive, ArchiveError> {
        let source: Arc<dyn ReadSource> = match &table.set {
            Some(set) => Arc::clone(set) as Arc<dyn ReadSource>,
            None => Arc::clone(&self.selected),
        };
        let mut hash = Sha256::new();
        hash.update(b"ArcForge game archive v1 ");
        hash.update(table.format);
        hash.update(source.len().to_le_bytes());
        hash.update((table.files.len() as u64).to_le_bytes());
        for member in &table.members {
            for word in [
                member.name.len() as u64,
                member.size,
                member.head.at,
                member.head.length,
                member.body.at,
                member.body.length,
                member.seconds.unwrap_or(0) as u64,
            ] {
                hash.update(word.to_le_bytes());
            }
            hash.update(&member.name);
            match member.sum {
                Sum::None => hash.update([0]),
                Sum::Crc32(sum) => hash.update(sum.to_le_bytes()),
                Sum::Md5(sum) => hash.update(sum),
            }
            hash.update([
                u8::from(member.directory),
                match member.problem {
                    None => 0,
                    Some(Problem::Unread(_)) => 1,
                    Some(Problem::Damaged(_)) => 2,
                },
            ]);
        }
        self.allow(table.members.len() as u64, 0)?;
        let entries = entries(&table, self.policy, self.cancel, self.progress)?;
        source.check_unchanged()?;
        let mut warnings = Vec::new();
        if let Some(damage) = &table.damage {
            warnings.push(format!("The archive is damaged: {damage}."));
        }
        warnings.append(&mut table.warnings);
        let uncompressed_size = entries
            .iter()
            .fold(0_u64, |sum, entry| sum.saturating_add(entry.size));
        Ok(OpenedArchive {
            format: table.format.into(),
            metadata_revision: format!("{:x}", hash.finalize()),
            contents: ArchiveContents {
                entries,
                compressed_size: source.len(),
                uncompressed_size,
                comment_hex: String::new(),
                warnings,
            },
            disabled: Vec::new(),
            session: Arc::new(MemberSession {
                source,
                opened_read: self.meter.total() - self.before,
                format: table,
            }),
        })
    }
}
