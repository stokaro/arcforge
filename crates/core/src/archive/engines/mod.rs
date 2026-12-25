//! The packages of game engines whose files ArcForge can read without a key:
//! Godot PCK (#1028), Ren'Py RPA (#1029), RPG Maker (#1030), the MPQ of
//! Blizzard's games (#1026, #1027) and Unity's bundles (#1031). They are only
//! read, and nothing in them is run.
//! `docs/game-engines.md` records the choices and the limits.

use std::fmt;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::Arc;

// The two hashes are of different versions of the `digest` crate.
use md5::{Digest as _, Md5};
use sha2::{Digest as _, Sha256};

use super::derived;
use super::members::fields::Fields;
use super::members::{CHUNK, Costs, Decoded, MemberFormat, MemberSession, entries, hex};
use super::provider::BudgetReader;
use super::registry::{
    ArchiveContents, ArchivePlacement, ArchiveProvider, OpenedArchive, ProgramArchive,
    ProgramSearch, ProviderSource, SignatureProbe,
};
use super::source::{
    Beside, HostFile, PROBE_BYTES, ReadMeter, ReadSource, Siblings, SidecarAccess, SourceSlice,
    SourceWindow, name_of,
};
use super::tar::part;
use super::zip_metadata::policy::EXTRACT_DEFAULT;
use super::{
    ArchiveCapability, ArchiveEntry, ArchiveError, ArchiveLimits, ArchivePassword,
    CancellationToken, EntryChecksum, EntryId, FilenamePolicy, FormatCapabilities, FormatDetail,
    MetadataOperation, MetadataPolicy, NameProvenance, NameResolution, OpenPhase, OpenProgress,
    OpenProgressSink, ProviderDescriptor, ProviderMetadataProperties, refused_by_decoder,
};

mod godot;
mod mpq;
mod renpy;
mod rpgmaker;
#[cfg(test)]
pub(in crate::archive) mod tests;
mod unity;

pub(crate) const PROVIDER: &str = "engines-rs";
pub(crate) const GODOT: &str = "godot-pck";
pub(crate) const RENPY: &str = "renpy";
pub(crate) const RPG_MAKER: &str = "rpg-maker";
pub(crate) const MPQ: &str = "mpq";
pub(crate) const UNITY: &str = "unity";

const STORED: &str = "stored";

/// Longer than any path of the systems that the engines run on. The names of
/// a table are in memory, so a hostile length must not decide their size.
const MAX_NAME: usize = 0x1_0000;

const POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Extract,
    "Extract files with filesystem defaults. The format records no times or attributes.",
    &[EXTRACT_DEFAULT],
);

fn invalid(name: &str, problem: impl fmt::Display) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("invalid {name}: {problem}"))
}

fn unsupported(name: &str, reason: impl fmt::Display) -> ArchiveError {
    ArchiveError::Unsupported(format!("{name}: {reason}"))
}

/// The checksums that a format records for a file.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Sums {
    crc32: Option<u32>,
    md5: Option<[u8; 16]>,
}

/// A file in the archive.
#[derive(Debug)]
struct Member<B> {
    /// As it is recorded.
    name: Vec<u8>,
    size: u64,
    packed: u64,
    /// Where it starts, for Info.
    at: u64,
    sums: Sums,
    codec: Option<String>,
    encrypted: bool,
    /// Why ArcForge does not read it.
    refusal: Option<String>,
    body: B,
}

/// What a file takes to read, besides its sizes.
#[derive(Clone, Copy, Debug, Default)]
struct Work {
    memory: u64,
    before: u64,
}

/// The package of one engine.
trait Kind: fmt::Debug + Send + Sync + Sized + 'static {
    const NAME: &'static str;
    const FORMAT: &'static str;
    /// Whether files of the format can have a checksum.
    const CHECKSUMS: bool;
    /// What `decode` needs to find a file.
    type Body: fmt::Debug + Send + Sync;
    type State: Default;

    /// Whether the format says that the name of a file is UTF-8.
    fn utf8(&self, member: &Member<Self::Body>) -> bool;
    fn work(&self, _member: &Member<Self::Body>) -> Work {
        Work::default()
    }
    /// Whether the packed data of a file is its own, and not a part of blocks
    /// that it shares with other files.
    fn separate(&self, _member: &Member<Self::Body>) -> bool {
        true
    }
    /// Give the bytes of a file to `output`, which compares them.
    fn decode(
        &self,
        member: &Member<Self::Body>,
        state: &mut Self::State,
        reader: &mut BudgetReader,
        output: &mut Checked<'_>,
    ) -> Result<(), ArchiveError>;
    /// Make the path of a file from its recorded name.
    fn path(&self, member: &Member<Self::Body>, name: &mut NameResolution);
    /// Whether `decode` compares a checksum of the file.
    fn checked(&self, member: &Member<Self::Body>) -> bool {
        member.sums != Sums::default()
    }
    /// Where a file without a checksum is stored as it is.
    fn window(&self, _member: &Member<Self::Body>) -> Option<SourceWindow> {
        None
    }
    /// What Info shows of the archive, or of a file.
    fn details(&self, member: Option<&Member<Self::Body>>) -> Vec<FormatDetail>;
    fn checks(&self) -> Vec<String>;
    /// What the source holds besides the files, as a clause.
    fn unlisted(&self) -> Option<String> {
        None
    }
    /// What is wrong with the archive besides its files, as a clause.
    fn damage(&self) -> Option<String> {
        None
    }
}

/// The files of an archive, collected within the limits of the open.
struct List<'a, B> {
    members: Vec<Member<B>>,
    names: u64,
    limits: &'a ArchiveLimits,
}

impl<'a, B> List<'a, B> {
    fn new(limits: &'a ArchiveLimits) -> Self {
        Self {
            members: Vec::new(),
            names: 0,
            limits,
        }
    }

    fn push(&mut self, member: Member<B>) -> Result<(), ArchiveError> {
        self.names += member.name.len() as u64;
        if self.members.len() as u64 >= self.limits.max_entries {
            return Err(ArchiveError::LimitExceeded("archive entry count".into()));
        }
        if self.names > self.limits.max_metadata_bytes {
            return Err(ArchiveError::LimitExceeded("archive metadata bytes".into()));
        }
        self.members.push(member);
        Ok(())
    }
}

#[derive(Debug)]
struct Archive<K: Kind> {
    kind: K,
    members: Vec<Member<K::Body>>,
    warnings: Vec<String>,
}

impl<K: Kind> Archive<K> {
    fn member(&self, id: EntryId) -> Option<&Member<K::Body>> {
        self.members.get(usize::try_from(id).ok()?)
    }
}

/// Passes a file on and compares its size and its checksums with the recorded
/// ones.
struct Checked<'a> {
    output: &'a mut dyn Decoded,
    crc32: Option<crc32fast::Hasher>,
    md5: Option<Md5>,
    left: u64,
    name: &'static str,
}

impl<'a> Checked<'a> {
    fn new(output: &'a mut dyn Decoded, size: u64, sums: Sums, name: &'static str) -> Self {
        Self {
            output,
            crc32: sums.crc32.map(|_| crc32fast::Hasher::new()),
            md5: sums.md5.map(|_| Md5::new()),
            left: size,
            name,
        }
    }

    fn take(&mut self, bytes: &[u8]) -> Result<(), ArchiveError> {
        self.left = self.left.checked_sub(bytes.len() as u64).ok_or_else(|| {
            invalid(
                self.name,
                "the data of a file is longer than its recorded size",
            )
        })?;
        if let Some(crc32) = &mut self.crc32 {
            crc32.update(bytes);
        }
        if let Some(md5) = &mut self.md5 {
            md5.update(bytes);
        }
        for part in bytes.chunks(CHUNK) {
            self.output.take(part)?;
        }
        Ok(())
    }

    /// `count` bytes were decoded only to reach the file.
    fn pass(&mut self, count: u64) -> Result<(), ArchiveError> {
        self.output.pass(count)
    }

    /// Copy `count` bytes from `at` as they are, after `change`.
    fn copy(
        &mut self,
        reader: &mut BudgetReader,
        at: u64,
        count: u64,
        change: &mut dyn FnMut(&mut [u8]),
    ) -> Result<(), ArchiveError> {
        if at.checked_add(count).is_none_or(|end| end > reader.len()) {
            return Err(invalid(self.name, "the data of a file lies outside it"));
        }
        reader.seek(SeekFrom::Start(at))?;
        let mut chunk = vec![0; CHUNK];
        let mut left = count;
        while left > 0 {
            let part = &mut chunk[..left.min(CHUNK as u64) as usize];
            reader
                .read_exact(part)
                .map_err(|error| self.damaged(error))?;
            change(part);
            self.take(part)?;
            left -= part.len() as u64;
        }
        Ok(())
    }

    /// Decoders report data that is not valid in several ways.
    fn damaged(&self, error: io::Error) -> ArchiveError {
        damaged(self.name, error)
    }

    fn finish(self, sums: Sums) -> Result<(), ArchiveError> {
        if self.left > 0 {
            return Err(invalid(
                self.name,
                "the data of a file is shorter than its recorded size",
            ));
        }
        if self.crc32.map(crc32fast::Hasher::finalize) != sums.crc32 {
            return Err(invalid(self.name, "the CRC-32 of a file does not match"));
        }
        if self.md5.map(|md5| md5.finalize().into()) != sums.md5 {
            return Err(invalid(self.name, "the MD5 of a file does not match"));
        }
        Ok(())
    }
}

fn damaged(name: &str, error: io::Error) -> ArchiveError {
    if error.kind() == io::ErrorKind::UnexpectedEof {
        invalid(name, "the data of a file is cut short")
    } else if refused_by_decoder(&error) {
        invalid(name, "the compressed data of a file is damaged")
    } else {
        error.into()
    }
}

impl<K: Kind> MemberFormat for Archive<K> {
    const NAME: &'static str = K::NAME;
    const CHECKSUMS: bool = K::CHECKSUMS;
    type State = K::State;

    fn costs(&self, id: EntryId) -> Option<Costs> {
        let member = self.member(id)?;
        let work = self.kind.work(member);
        Some(Costs {
            size: Some(member.size),
            packed: member.packed,
            memory: work.memory + CHUNK as u64,
            before: work.before,
        })
    }

    fn is_directory(&self, _id: EntryId) -> bool {
        false
    }

    fn refusal(&self, id: EntryId) -> Option<&str> {
        self.member(id)?.refusal.as_deref()
    }

    fn checked(&self, id: EntryId) -> bool {
        self.member(id)
            .is_some_and(|member| self.kind.checked(member))
    }

    fn window(&self, id: EntryId) -> Option<SourceWindow> {
        self.member(id)
            .filter(|member| member.refusal.is_none())
            .and_then(|member| self.kind.window(member))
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
        let mut output = Checked::new(output, member.size, member.sums, K::NAME);
        self.kind.decode(member, state, reader, &mut output)?;
        output.finish(member.sums)
    }

    fn properties(&self, entry: Option<EntryId>) -> ProviderMetadataProperties {
        let member = entry.and_then(|id| self.member(id));
        let mut details = Vec::new();
        if entry.is_none() || member.is_some() {
            details = self.kind.details(member);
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
            false,
            member.at,
        );
        entry.name = part::resolve(&member.name, self.kind.utf8(member), policy.choice_for(id));
        self.kind.path(member, &mut entry.name);
        let packed = self.kind.separate(member).then_some(member.packed);
        entry.compressed_size = packed.unwrap_or(0);
        entry.container.packed_size = packed;
        entry.container.codec = member.codec.clone();
        entry.encrypted = member.encrypted;
        if let Some(crc32) = member.sums.crc32 {
            entry.crc32 = crc32;
            entry.container.checksums.push(EntryChecksum::crc32(crc32));
        }
        if let Some(md5) = &member.sums.md5 {
            entry.container.checksums.push(EntryChecksum::md5(md5));
        }
        Some(entry)
    }

    fn unlisted(&self) -> Option<String> {
        self.kind.unlisted()
    }

    fn damage(&self) -> Option<String> {
        self.kind.damage()
    }
}

/// Replace what `change` finds in a name that could be read as text.
fn rename(name: &mut NameResolution, change: impl FnOnce(&str) -> String) {
    if name.provenance != NameProvenance::EscapedBytes {
        name.display = change(&name.display);
    }
}

/// What the readers need to open a file.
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

    /// Refuse to keep more than the open may read of tables and names.
    fn metadata(&self, bytes: u64) -> Result<(), ArchiveError> {
        if bytes > self.limits.max_metadata_bytes {
            return Err(ArchiveError::LimitExceeded("archive metadata bytes".into()));
        }
        Ok(())
    }

    fn report(&self, done: u64, total: u64) {
        self.progress
            .report(OpenProgress::entries(OpenPhase::Reading, done, Some(total)));
    }

    fn report_bytes(&self, done: u64, total: u64) {
        self.progress
            .report(OpenProgress::bytes(OpenPhase::Reading, done, Some(total)));
    }

    /// Make the document. `facts` are the values that its format has besides
    /// the files and that change how they are read.
    fn finish<K: Kind>(
        self,
        archive: Archive<K>,
        facts: &[u64],
        opened_read: u64,
    ) -> Result<OpenedArchive, ArchiveError> {
        let mut hash = Sha256::new();
        hash.update(b"ArcForge game archive v1 ");
        hash.update(K::FORMAT);
        hash.update(self.source.len().to_le_bytes());
        for fact in facts {
            hash.update(fact.to_le_bytes());
        }
        for member in &archive.members {
            for word in [
                member.name.len() as u64,
                member.at,
                member.size,
                member.packed,
                u64::from(member.sums.crc32.unwrap_or(0)),
            ] {
                hash.update(word.to_le_bytes());
            }
            hash.update(&member.name);
            hash.update(member.sums.md5.unwrap_or_default());
            hash.update([u8::from(member.refusal.is_some())]);
        }
        let entries = entries(&archive, self.policy, self.cancel, self.progress)?;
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
                warnings: archive.warnings.clone(),
            },
            disabled: Vec::new(),
            session: Arc::new(MemberSession::new(self.source, archive, opened_read)),
        })
    }
}

fn variant(id: &str, label: &str, extension: &str, codecs: &[&str]) -> FormatCapabilities {
    let codecs: Vec<String> = codecs.iter().map(|&codec| codec.into()).collect();
    FormatCapabilities {
        id: id.into(),
        label: label.into(),
        extension: extension.into(),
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
        // Only the files of a Unity bundle share blocks.
        solid_streams: id == UNITY,
        metadata_policies: vec![POLICY],
        write: false,
    }
}

/// The format of a file that starts with `prefix`.
fn format_of(prefix: &[u8]) -> Option<&'static str> {
    if godot::recognizes(prefix) {
        Some(GODOT)
    } else if renpy::recognizes(prefix) {
        Some(RENPY)
    } else if rpgmaker::recognizes(prefix) {
        Some(RPG_MAKER)
    } else if mpq::recognizes(prefix) {
        Some(MPQ)
    } else if unity::recognizes(prefix) {
        Some(UNITY)
    } else {
        None
    }
}

/// The format of a file named `name`, which can have no signature.
fn named_format(name: &str, prefix: &[u8]) -> Option<&'static str> {
    format_of(prefix).or_else(|| renpy::is_index(name, prefix).then_some(RENPY))
}

fn open(
    opening: Opening<'_>,
    name: &str,
    beside: Beside<'_>,
) -> Result<OpenedArchive, ArchiveError> {
    let end = opening.source.len();
    opening
        .progress
        .report(OpenProgress::bytes(OpenPhase::Reading, 0, None));
    let mut reader = opening.reader();
    let mut prefix = vec![0; end.min(PROBE_BYTES as u64) as usize];
    reader.read_at(0, &mut prefix)?;
    match named_format(name, &prefix) {
        Some(GODOT) => godot::open(opening, reader, 0, end),
        Some(RENPY) => renpy::open(opening, reader, name, beside),
        Some(RPG_MAKER) => rpgmaker::open(opening, reader),
        Some(MPQ) => mpq::open(opening, reader),
        Some(UNITY) => unity::open(opening, reader),
        // The signature is after the start of the map.
        None if prefix.starts_with(mpq::MAP) => mpq::open(opening, reader),
        _ => Err(ArchiveError::Unsupported(
            "The file is no archive of a game engine that ArcForge reads.".into(),
        )),
    }
}

pub(crate) struct EngineProvider;

impl ArchiveProvider for EngineProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: PROVIDER.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            variants: vec![
                variant(GODOT, "Godot PCK", "pck", &[STORED]),
                variant(RENPY, "Ren'Py archive", "rpa", &[STORED]),
                variant(RPG_MAKER, "RPG Maker archive", "rgssad", &[STORED]),
                variant(
                    MPQ,
                    "MPQ archive",
                    "mpq",
                    &[STORED, mpq::PACKED, mpq::PKWARE],
                ),
                variant(
                    UNITY,
                    "Unity bundle",
                    "unity3d",
                    &[STORED, unity::LZ4, unity::LZMA, unity::ZSTD],
                ),
            ],
        }
    }

    fn recognizes(&self, prefix: &[u8]) -> bool {
        format_of(prefix).is_some()
    }

    fn signature_at(&self, prefix: &[u8]) -> Option<SignatureProbe> {
        prefix.starts_with(mpq::MAP).then_some(SignatureProbe {
            offset: mpq::MAP_HEADER,
            length: mpq::SIGNATURE.len(),
            identify: |bytes| (bytes == mpq::SIGNATURE).then_some(MPQ),
        })
    }

    fn recognizes_name(&self, name: &str, prefix: &[u8]) -> bool {
        renpy::is_index(name, prefix)
    }

    fn recognized_format(&self, name: &str, prefix: &[u8]) -> Option<String> {
        named_format(name, prefix).map(Into::into)
    }

    fn needs_sidecars(&self, format: &str) -> bool {
        format == RENPY
    }

    fn reads_siblings(&self) -> bool {
        true
    }

    fn recognizes_after_program(&self, prefix: &[u8]) -> bool {
        prefix.starts_with(b"MZ") || prefix.starts_with(b"\x7fELF")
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
        let found = godot::in_program(&mut reader)?;
        Ok(ProgramSearch {
            bytes_read: reader.bytes_read(),
            archive: found.map_or(ProgramArchive::None, |(start, _)| {
                ProgramArchive::Contents {
                    format: GODOT,
                    start,
                }
            }),
        })
    }

    fn open_after_program(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
    ) -> Result<Option<OpenedArchive>, ArchiveError> {
        self.open_after_program_with_progress(
            source,
            policy,
            limits,
            cancel,
            password,
            &OpenProgressSink::default(),
        )
    }

    fn open_after_program_with_progress(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<Option<OpenedArchive>, ArchiveError> {
        self.open_with_sidecars(
            source,
            ArchivePlacement::AfterProgram { start: None },
            None,
            policy,
            limits,
            cancel,
            password,
            progress,
        )
    }

    fn reads_windows(&self) -> bool {
        true
    }

    fn meters_reads(&self) -> bool {
        true
    }

    fn reads_lent(&self) -> bool {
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
        self.open_with_progress(
            source,
            policy,
            limits,
            cancel,
            password,
            &OpenProgressSink::default(),
        )
    }

    fn open_with_progress(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        cancel.check()?;
        let ProviderSource { path, file, meter } = source;
        let host = Arc::new(HostFile::from_open(path, file, None, true)?);
        self.open_lent(host, &meter, policy, limits, cancel, password, progress)
    }

    fn open_window(
        &self,
        source: ProviderSource,
        window: SourceWindow,
        meter: &ReadMeter,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        cancel.check()?;
        let host = HostFile::from_open(source.path, source.file, None, true)?;
        let slice = SourceSlice::new(Arc::new(host), window.start(), window.len())?;
        self.open_lent(
            Arc::new(slice),
            meter,
            policy,
            limits,
            cancel,
            password,
            progress,
        )
    }

    fn open_lent(
        &self,
        source: Arc<dyn ReadSource>,
        meter: &ReadMeter,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        let name = name_of(&*source);
        let opening = Opening {
            source,
            meter,
            policy,
            limits,
            cancel,
            progress,
        };
        open(opening, &name, Beside::Alone)
    }

    fn open_with_siblings(
        &self,
        source: Arc<dyn ReadSource>,
        siblings: &Siblings<'_>,
        meter: &ReadMeter,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        let opening = Opening {
            source,
            meter,
            policy,
            limits,
            cancel,
            progress,
        };
        open(opening, siblings.name(), Beside::Archive(siblings))
    }

    fn open_with_sidecars(
        &self,
        source: ProviderSource,
        placement: ArchivePlacement,
        sidecars: Option<&SidecarAccess>,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<Option<OpenedArchive>, ArchiveError> {
        cancel.check()?;
        let ArchivePlacement::AfterProgram { start } = placement else {
            let Some(access) = sidecars else {
                return self
                    .open_with_progress(source, policy, limits, cancel, password, progress)
                    .map(Some);
            };
            let ProviderSource { path, file, meter } = source;
            let (source, beside) = Beside::selected(&path, file, access)?;
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy())
                .unwrap_or_default();
            let opening = Opening {
                source,
                meter: &meter,
                policy,
                limits,
                cancel,
                progress,
            };
            return open(opening, &name, beside).map(Some);
        };
        let ProviderSource { path, file, meter } = source;
        let opening = Opening {
            source: Arc::new(HostFile::from_open(path, file, None, true)?),
            meter: &meter,
            policy,
            limits,
            cancel,
            progress,
        };
        let mut reader = opening.reader();
        match (godot::in_program(&mut reader)?, start) {
            (Some((at, end)), start) if start.is_none_or(|start| start == at) => {
                godot::open(opening, reader, at, end).map(Some)
            }
            (_, Some(_)) => Err(ArchiveError::SourceChanged),
            (_, None) => Ok(None),
        }
    }
}
