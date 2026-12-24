//! Installers whose files follow a program or a shell script: install4j
//! (#1019), Wise (#1020) and CreateInstall (#1021). The program is never
//! run, and neither is a script. `docs/setup-programs.md` records the
//! choices and the limits.

use std::fmt;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::sync::Arc;

use sha2::{Digest, Sha256};

use super::derived::{self, dos_time};
use super::members::{CHUNK, Costs, Decoded, MemberFormat, MemberSession, entries, hex};
use super::program;
use super::provider::{BudgetReader, codec_name};
use super::registry::{
    ArchiveContents, ArchivePlacement, ArchiveProvider, OpenedArchive, ProgramArchive,
    ProgramSearch, ProviderSource,
};
use super::source::{HostFile, ReadMeter, ReadSource, SidecarAccess, SourceWindow};
use super::tar::part;
use super::zip_metadata::policy::EXTRACT_DEFAULT;
use super::{
    ArchiveCapability, ArchiveEntry, ArchiveError, ArchiveLimits, ArchivePassword,
    CancellationToken, EntryChecksum, EntryId, FilenamePolicy, FormatCapabilities, FormatDetail,
    MetadataOperation, MetadataPolicy, ModifiedTime, NameProvenance, NameResolution, OpenPhase,
    OpenProgress, OpenProgressSink, ProviderDescriptor, ProviderMetadataProperties,
};

mod createinstall;
mod install4j;
mod lzge;
#[cfg(test)]
pub(in crate::archive) mod tests;
mod wise;
mod zipped;

pub(crate) const PROVIDER: &str = "installers-rs";
pub(crate) const INSTALL4J: &str = "install4j";
pub(crate) const WISE: &str = "wise";
pub(crate) const CREATEINSTALL: &str = "createinstall";

/// The third kind in messages.
const CREATEINSTALL_NAME: &str = "CreateInstall";

/// The folder for what an installer packs for itself and does not install,
/// as for NSIS.
const OWN: &str = "Installer data/";

const STORED: &str = "stored";
const DEFLATE: &str = "deflate";
const LZMA: &str = "lzma";
const LZGE: &str = "lzge";

const POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Extract,
    "Extract files with filesystem defaults. A DOS time has no time zone, so it is shown and not restored. Attributes are shown.",
    &[EXTRACT_DEFAULT],
);

fn invalid(name: &str, problem: impl fmt::Display) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("invalid {name} installer: {problem}"))
}

fn unsupported(name: &str, reason: impl fmt::Display) -> ArchiveError {
    ArchiveError::Unsupported(format!("{name} installer: {reason}"))
}

/// Reads fields one after another, never past `end`.
struct Fields<'a> {
    reader: BufReader<&'a mut BudgetReader>,
    at: u64,
    end: u64,
    /// What the fields are part of, for messages.
    name: &'static str,
}

impl<'a> Fields<'a> {
    fn new(
        reader: &'a mut BudgetReader,
        at: u64,
        end: u64,
        name: &'static str,
    ) -> Result<Self, ArchiveError> {
        if at > end || end > reader.len() {
            return Err(invalid(name, "its header lies outside the file"));
        }
        reader.seek(SeekFrom::Start(at))?;
        Ok(Self {
            reader: BufReader::with_capacity(4096, reader),
            at,
            end,
            name,
        })
    }

    fn room(&self, count: u64) -> Result<u64, ArchiveError> {
        self.at
            .checked_add(count)
            .filter(|&end| end <= self.end)
            .ok_or_else(|| {
                invalid(
                    self.name,
                    format_args!("the field at byte {} runs past the end", self.at),
                )
            })
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], ArchiveError> {
        let end = self.room(N as u64)?;
        let mut bytes = [0; N];
        self.reader.read_exact(&mut bytes)?;
        self.at = end;
        Ok(bytes)
    }

    fn u8(&mut self) -> Result<u8, ArchiveError> {
        Ok(self.array::<1>()?[0])
    }

    fn u16(&mut self) -> Result<u16, ArchiveError> {
        Ok(u16::from_le_bytes(self.array()?))
    }

    fn u32(&mut self) -> Result<u32, ArchiveError> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    fn u64(&mut self) -> Result<u64, ArchiveError> {
        Ok(u64::from_le_bytes(self.array()?))
    }

    /// `count` bytes to keep, at most `most`.
    fn bytes(&mut self, count: u64, most: usize) -> Result<Vec<u8>, ArchiveError> {
        let end = self.room(count)?;
        let count = usize::try_from(count)
            .ok()
            .filter(|&count| count <= most)
            .ok_or_else(|| {
                invalid(
                    self.name,
                    format_args!("the field at byte {} is too long", self.at),
                )
            })?;
        let mut bytes = vec![0; count];
        self.reader.read_exact(&mut bytes)?;
        self.at = end;
        Ok(bytes)
    }

    /// The bytes before the next NUL, at most `most`.
    fn text(&mut self, most: usize) -> Result<Vec<u8>, ArchiveError> {
        let mut text = Vec::new();
        let room = (self.end - self.at).min(most as u64 + 1);
        (&mut self.reader).take(room).read_until(0, &mut text)?;
        self.at += text.len() as u64;
        if text.pop() != Some(0) {
            return Err(invalid(
                self.name,
                format_args!("the text before byte {} has no end", self.at),
            ));
        }
        Ok(text)
    }

    fn skip(&mut self, count: u64) -> Result<(), ArchiveError> {
        let end = self.room(count)?;
        match i64::try_from(count) {
            Ok(count) => self.reader.seek_relative(count)?,
            Err(_) => return Err(invalid(self.name, "a field is too long")),
        }
        self.at = end;
        Ok(())
    }
}

/// When a file was changed.
#[derive(Clone, Copy, Debug)]
enum Written {
    Unknown,
    Dos {
        date: u16,
        time: u16,
    },
    /// Steps of 100 ns since 1601.
    Windows(u64),
}

/// A file that an installer packs.
#[derive(Debug)]
struct Member<B> {
    /// As it is recorded.
    name: Vec<u8>,
    utf8: bool,
    /// The installer keeps it for itself, or does not say where it goes.
    own: bool,
    directory: bool,
    encrypted: bool,
    size: u64,
    packed: u64,
    /// Where it is in the file, or in the data it is packed with.
    at: u64,
    crc32: Option<u32>,
    codec: Option<String>,
    written: Written,
    /// Why ArcForge does not read it.
    refusal: Option<String>,
    body: B,
}

/// What a file of one kind of installer takes to read, besides its sizes.
#[derive(Clone, Copy, Debug, Default)]
struct Work {
    memory: u64,
    before: u64,
}

/// One kind of installer.
trait Kind: fmt::Debug + Send + Sync + Sized + 'static {
    const NAME: &'static str;
    const FORMAT: &'static str;
    /// What `decode` needs to find a file.
    type Body: fmt::Debug + Send + Sync;
    type State: Default;

    fn work(&self, member: &Member<Self::Body>) -> Work;
    /// Give the bytes of a file to `output`, which compares them.
    fn decode(
        setup: &Setup<Self>,
        index: usize,
        state: &mut Self::State,
        reader: &mut BudgetReader,
        output: &mut Checked<'_>,
    ) -> Result<(), ArchiveError>;
    /// Make the path of a file from its recorded name.
    fn path(&self, _member: &Member<Self::Body>, name: &mut NameResolution) {
        name.separate_backslashes();
    }
    /// Whether `decode` compares a checksum of a file.
    fn checked(&self, member: &Member<Self::Body>) -> bool {
        member.crc32.is_some()
    }
    /// What Info shows of the installer, or of a file.
    fn details(&self, member: Option<&Member<Self::Body>>) -> Vec<FormatDetail>;
    fn checks(&self) -> Vec<String>;
    /// What is in the installer besides the files, as a clause. It is never
    /// nothing, because no list has the program or the script.
    fn unlisted(&self) -> String;
}

#[derive(Debug)]
struct Setup<K: Kind> {
    kind: K,
    /// Where the data of the installer starts.
    start: u64,
    members: Vec<Member<K::Body>>,
    warnings: Vec<String>,
}

impl<K: Kind> Setup<K> {
    fn member(&self, id: EntryId) -> Option<&Member<K::Body>> {
        self.members.get(usize::try_from(id).ok()?)
    }
}

/// Passes a file on and compares its size and its CRC-32 with the recorded
/// ones.
struct Checked<'a> {
    output: &'a mut dyn Decoded,
    crc: crc32fast::Hasher,
    left: u64,
    name: &'static str,
}

impl Checked<'_> {
    fn take(&mut self, bytes: &[u8]) -> Result<(), ArchiveError> {
        self.left = self.left.checked_sub(bytes.len() as u64).ok_or_else(|| {
            invalid(
                self.name,
                "the data of a file is longer than its recorded size",
            )
        })?;
        self.crc.update(bytes);
        for part in bytes.chunks(CHUNK) {
            self.output.take(part)?;
        }
        Ok(())
    }

    fn pass(&mut self, count: u64) -> Result<(), ArchiveError> {
        self.output.pass(count)
    }

    /// Copy `input` to its end.
    fn copy(&mut self, input: &mut dyn Read) -> Result<(), ArchiveError> {
        let mut chunk = vec![0; CHUNK];
        loop {
            let count = input
                .read(&mut chunk)
                .map_err(|error| self.damaged(error))?;
            if count == 0 {
                return Ok(());
            }
            self.take(&chunk[..count])?;
        }
    }

    /// Decoders report data that is not valid in several ways.
    fn damaged(&self, error: io::Error) -> ArchiveError {
        match error.kind() {
            io::ErrorKind::InvalidInput | io::ErrorKind::InvalidData => {
                invalid(self.name, "the compressed data of a file is damaged")
            }
            io::ErrorKind::UnexpectedEof => invalid(self.name, "the data of a file is cut short"),
            _ => error.into(),
        }
    }

    fn finish(self, crc32: Option<u32>) -> Result<(), ArchiveError> {
        if self.left > 0 {
            return Err(invalid(
                self.name,
                "the data of a file is shorter than its recorded size",
            ));
        }
        if crc32.is_some_and(|crc32| crc32 != self.crc.finalize()) {
            return Err(invalid(self.name, "the CRC-32 of a file does not match"));
        }
        Ok(())
    }
}

impl<K: Kind> MemberFormat for Setup<K> {
    const NAME: &'static str = K::NAME;
    const CHECKSUMS: bool = true;
    type State = K::State;

    fn costs(&self, id: EntryId) -> Option<Costs> {
        let member = self.member(id)?;
        let work = self.kind.work(member);
        Some(Costs {
            size: Some(member.size),
            packed: member.packed,
            memory: work.memory + 2 * CHUNK as u64,
            before: work.before,
        })
    }

    fn is_directory(&self, id: EntryId) -> bool {
        self.member(id).is_some_and(|member| member.directory)
    }

    fn refusal(&self, id: EntryId) -> Option<&str> {
        self.member(id)?.refusal.as_deref()
    }

    fn checked(&self, id: EntryId) -> bool {
        self.member(id)
            .is_some_and(|member| member.directory || self.kind.checked(member))
    }

    fn decode(
        &self,
        id: EntryId,
        state: &mut K::State,
        reader: &mut BudgetReader,
        output: &mut dyn Decoded,
    ) -> Result<(), ArchiveError> {
        let member = self.member(id).ok_or(ArchiveError::EntryNotFound(id))?;
        reader.check()?;
        if member.directory {
            return Ok(());
        }
        let mut output = Checked {
            output,
            crc: crc32fast::Hasher::new(),
            left: member.size,
            name: K::NAME,
        };
        K::decode(self, id as usize, state, reader, &mut output)?;
        output.finish(member.crc32)
    }

    fn properties(&self, entry: Option<EntryId>) -> ProviderMetadataProperties {
        let mut details = match entry {
            None => vec![FormatDetail::new(
                "Installer data starts at",
                format!("byte {}", self.start),
            )],
            Some(_) => Vec::new(),
        };
        let member = entry.and_then(|id| self.member(id));
        if entry.is_none() || member.is_some() {
            details.extend(self.kind.details(member));
        }
        if entry.is_none() {
            details.push(FormatDetail::new("Checks", self.kind.checks().join(" ")));
        }
        ProviderMetadataProperties {
            header_encrypted: entry.is_none().then_some(false),
            volume_count: entry.is_none().then_some(1),
            decoded_comment: None,
            comment_encoding: None,
            format_details: details,
        }
    }

    fn checks(&self) -> Vec<String> {
        self.kind.checks()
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
            member.at,
        );
        entry.name = part::resolve(&member.name, member.utf8, policy.choice_for(id));
        self.kind.path(member, &mut entry.name);
        if member.directory {
            let path = entry.name.display.trim_end_matches('/').len();
            entry.name.display.truncate(path);
            entry.name.display.push('/');
        }
        if member.own {
            entry.name.display.insert_str(0, OWN);
        }
        entry.compressed_size = member.packed;
        entry.container.packed_size = Some(member.packed);
        entry.container.codec = member.codec.clone();
        entry.encrypted = member.encrypted;
        if let Some(crc32) = member.crc32 {
            entry.crc32 = crc32;
            entry.container.checksums = vec![EntryChecksum::crc32(crc32)];
        }
        match member.written {
            Written::Unknown => {}
            Written::Dos { date, time } => {
                let (dos_seconds, modified) = dos_time(date, time);
                entry.modified = modified;
                entry.modified_time.dos_seconds = dos_seconds;
            }
            Written::Windows(ticks) => {
                let seconds = (ticks / 10_000_000) as i64 - 11_644_473_600;
                entry.modified = part::utc_text(seconds);
                entry.modified_time = ModifiedTime {
                    utc_seconds: Some(seconds),
                    dos_seconds: None,
                };
            }
        }
        Some(entry)
    }

    fn unlisted(&self) -> Option<String> {
        Some(self.kind.unlisted())
    }
}

/// Replace what `change` finds in a name that could be read as text.
fn rename(name: &mut NameResolution, change: impl FnOnce(&str) -> String) {
    if name.provenance != NameProvenance::EscapedBytes {
        name.display = change(&name.display);
    }
}

/// What detection found in a file, and where its data starts.
enum Found {
    Install4j(install4j::Medium),
    Wise(wise::Header),
    CreateInstall(createinstall::Launcher),
}

impl Found {
    fn format(&self) -> &'static str {
        match self {
            Self::Install4j(_) => INSTALL4J,
            Self::Wise(_) => WISE,
            Self::CreateInstall(_) => CREATEINSTALL,
        }
    }

    fn start(&self) -> u64 {
        match self {
            Self::Install4j(medium) => medium.start(),
            Self::Wise(header) => header.start,
            Self::CreateInstall(launcher) => launcher.start(),
        }
    }
}

fn find(reader: &mut BudgetReader) -> Result<Option<Found>, ArchiveError> {
    if let Some(medium) = install4j::script(reader)? {
        return Ok(Some(Found::Install4j(medium)));
    }
    let Some(span) = program::after(reader)? else {
        return Ok(None);
    };
    if let Some(medium) = install4j::launcher(reader, span)? {
        return Ok(Some(Found::Install4j(medium)));
    }
    if let Some(header) = wise::header(reader, span)? {
        return Ok(Some(Found::Wise(header)));
    }
    Ok(createinstall::launcher(reader, span)?.map(Found::CreateInstall))
}

/// What the readers of the three kinds need to open a file.
struct Opening<'a> {
    source: Arc<dyn ReadSource>,
    meter: &'a ReadMeter,
    policy: &'a FilenamePolicy,
    limits: &'a ArchiveLimits,
    cancel: &'a CancellationToken,
    progress: &'a OpenProgressSink,
}

impl Opening<'_> {
    fn reader(&self) -> BudgetReader {
        BudgetReader::over_source(
            Arc::clone(&self.source),
            Some(self.meter.clone()),
            self.limits,
            self.cancel,
        )
    }

    fn report(&self, done: u64, total: u64) {
        self.progress
            .report(OpenProgress::bytes(OpenPhase::Reading, done, Some(total)));
    }

    fn finish<K: Kind>(
        self,
        setup: Setup<K>,
        opened_read: u64,
    ) -> Result<OpenedArchive, ArchiveError> {
        let mut hash = Sha256::new();
        hash.update(b"ArcForge installer v1 ");
        hash.update(K::FORMAT);
        hash.update(self.source.len().to_le_bytes());
        hash.update(setup.start.to_le_bytes());
        for member in &setup.members {
            for word in [
                member.name.len() as u64,
                member.at,
                member.size,
                member.packed,
                u64::from(member.crc32.unwrap_or(0)),
            ] {
                hash.update(word.to_le_bytes());
            }
            hash.update(&member.name);
            hash.update([
                u8::from(member.own),
                u8::from(member.crc32.is_some()),
                u8::from(member.refusal.is_some()),
            ]);
        }
        if setup.members.len() as u64 > self.limits.max_entries {
            return Err(ArchiveError::LimitExceeded("installer entry count".into()));
        }
        let entries = entries(&setup, self.policy, self.cancel, self.progress)?;
        self.source.check_unchanged()?;
        let uncompressed_size = entries
            .iter()
            .fold(0_u64, |sum, entry| sum.saturating_add(entry.size));
        Ok(OpenedArchive {
            format: K::FORMAT.into(),
            metadata_revision: format!("{:x}", hash.finalize()),
            contents: ArchiveContents {
                entries,
                compressed_size: self.source.len(),
                uncompressed_size,
                comment_hex: String::new(),
                warnings: setup.warnings.clone(),
            },
            disabled: Vec::new(),
            session: Arc::new(MemberSession {
                source: self.source,
                format: setup,
                opened_read,
            }),
        })
    }
}

fn variant(id: &str, label: &str, codecs: &[&str], solid: bool) -> FormatCapabilities {
    let codecs: Vec<String> = codecs.iter().map(|&codec| codec.into()).collect();
    FormatCapabilities {
        id: id.into(),
        label: label.into(),
        extension: String::new(),
        operations: vec![
            ArchiveCapability::List,
            ArchiveCapability::Info,
            ArchiveCapability::Preview,
            ArchiveCapability::Extract,
            ArchiveCapability::Test,
            ArchiveCapability::Hash,
            ArchiveCapability::ReinterpretNames,
        ],
        preview_compression: codecs.clone(),
        extraction_compression: codecs,
        write_compression: Vec::new(),
        write_encryption: Vec::new(),
        encrypted_content: false,
        encrypted_headers: false,
        multi_disk: false,
        solid_streams: solid,
        metadata_policies: vec![POLICY],
        write: false,
    }
}

pub(crate) struct InstallerProvider;

impl InstallerProvider {
    #[allow(clippy::too_many_arguments)]
    fn open_from(
        source: ProviderSource,
        start: Option<u64>,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        progress: &OpenProgressSink,
    ) -> Result<Option<OpenedArchive>, ArchiveError> {
        cancel.check()?;
        let ProviderSource { path, file, meter } = source;
        let host = HostFile::from_open(path, file, None, true)?;
        progress.report(OpenProgress::bytes(OpenPhase::Reading, 0, None));
        let opening = Opening {
            source: Arc::new(host),
            meter: &meter,
            policy,
            limits,
            cancel,
            progress,
        };
        let mut reader = opening.reader();
        let found = find(&mut reader)?;
        let Some(found) = found.filter(|found| start.is_none_or(|at| at == found.start())) else {
            return match start {
                Some(_) => Err(ArchiveError::SourceChanged),
                None => Ok(None),
            };
        };
        match found {
            Found::Install4j(medium) => install4j::open(opening, reader, medium),
            Found::Wise(header) => wise::open(opening, reader, header),
            Found::CreateInstall(launcher) => createinstall::open(opening, reader, launcher),
        }
        .map(Some)
    }
}

impl ArchiveProvider for InstallerProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: PROVIDER.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            variants: vec![
                variant(
                    INSTALL4J,
                    "install4j installer",
                    &[STORED, DEFLATE, LZMA],
                    true,
                ),
                variant(WISE, "Wise installer", &[STORED, DEFLATE], false),
                variant(
                    CREATEINSTALL,
                    "CreateInstall installer",
                    &[STORED, LZGE],
                    true,
                ),
            ],
        }
    }

    /// The program or the script in front decides what the file is.
    fn recognizes(&self, _prefix: &[u8]) -> bool {
        false
    }

    fn recognizes_after_program(&self, prefix: &[u8]) -> bool {
        prefix.starts_with(b"MZ") || prefix.starts_with(b"#!")
    }

    fn locate_after_program(
        &self,
        file: &File,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _progress: &OpenProgressSink,
    ) -> Result<ProgramSearch, ArchiveError> {
        let window = SourceWindow::whole(file.metadata()?.len());
        let mut reader = BudgetReader::windowed(file.try_clone()?, window, None, limits, cancel);
        let found = find(&mut reader)?;
        Ok(ProgramSearch {
            bytes_read: reader.bytes_read(),
            archive: found.map_or(ProgramArchive::None, |found| ProgramArchive::Contents {
                format: found.format(),
                start: found.start(),
            }),
        })
    }

    fn open_after_program(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _password: Option<&ArchivePassword>,
    ) -> Result<Option<OpenedArchive>, ArchiveError> {
        let progress = OpenProgressSink::default();
        Self::open_from(source, None, policy, limits, cancel, &progress)
    }

    fn open_after_program_with_progress(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<Option<OpenedArchive>, ArchiveError> {
        Self::open_from(source, None, policy, limits, cancel, progress)
    }

    fn open_with_sidecars(
        &self,
        source: ProviderSource,
        placement: ArchivePlacement,
        _sidecars: Option<&SidecarAccess>,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<Option<OpenedArchive>, ArchiveError> {
        let start = match placement {
            ArchivePlacement::AfterProgram { start } => start,
            ArchivePlacement::Whole => None,
        };
        Self::open_from(source, start, policy, limits, cancel, progress)
    }

    fn meters_reads(&self) -> bool {
        true
    }

    fn open(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
    ) -> Result<OpenedArchive, ArchiveError> {
        self.open_after_program(source, policy, limits, cancel, password)?
            .ok_or_else(|| ArchiveError::Unsupported("The file holds no installer data".into()))
    }
}
