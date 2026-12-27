//! The provider that opens a single-file stream as a one-entry document.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Instant, SystemTime};

use same_file::Handle;
use sha2::{Digest, Sha256};

use super::super::registry::{
    ArchiveContents, ArchivePlacement, ArchiveProvider, ArchiveSession, OpenedArchive,
    ProviderSource,
};
use super::super::source::{
    ReadMeter, ReadSource, SidecarAccess, SidecarKind, SidecarReference, SidecarRequest,
    SourceFile, open_regular, split,
};
use super::super::zip_metadata::policy::RESTORE_TIMES;
use super::super::{
    ArchiveCapability, ArchiveEntry, ArchiveError, ArchiveLimits, ArchiveStream, CancellationToken,
    DownloadMark, EntryAccess, EntryChecksum, EntryFacts, EntryId, EntryKind, EntryStream,
    FilenamePolicy, FormatCapabilities, FormatDetail, ModifiedTime, NameProvenance, NameResolution,
    NameState, OpenPhase, OpenProgress, OpenProgressSink, ProviderDescriptor,
    ProviderMetadataProperties, StreamLimits, StreamProgress, StreamTotals, StreamedEntry,
};
use super::decode::{ZstdDictionary, ZstdFrame, decode_with};
use super::encode::{STREAM_CREATE_POLICY, STREAM_EXTRACT_POLICY};
use super::{
    DecodeBudget, Decoded, STREAM_PROVIDER, StreamFacts, StreamFormat, packed_game_name,
    read_facts, szdd_name,
};

/// The bytes read to recognize a format and to fingerprint the source.
const HEAD_BYTES: u64 = 512;

#[derive(Default)]
pub(in crate::archive) struct StreamProvider {
    explicit: Option<StreamFormat>,
}

fn variant(format: StreamFormat) -> FormatCapabilities {
    let mut operations = vec![
        ArchiveCapability::List,
        ArchiveCapability::Info,
        ArchiveCapability::Preview,
        ArchiveCapability::Extract,
        ArchiveCapability::Test,
        ArchiveCapability::Hash,
    ];
    let codec = vec![format.codec().to_owned()];
    let mut metadata_policies = vec![STREAM_EXTRACT_POLICY];
    if format == StreamFormat::Gzip {
        metadata_policies.push(RESTORE_TIMES);
    }
    if format.writes() {
        operations.push(ArchiveCapability::Create);
        metadata_policies.insert(0, STREAM_CREATE_POLICY);
    }
    FormatCapabilities {
        id: format.id().into(),
        label: format.label().into(),
        extension: format.extension().into(),
        operations,
        preview_compression: codec.clone(),
        extraction_compression: codec.clone(),
        write_compression: if format.writes() { codec } else { Vec::new() },
        encrypted_content: false,
        multi_disk: false,
        write_encryption: Vec::new(),
        encrypted_headers: false,
        solid_streams: false,
        metadata_policies,
        write: format.writes(),
    }
}

impl ArchiveProvider for StreamProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: STREAM_PROVIDER.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            variants: StreamFormat::ALL.into_iter().map(variant).collect(),
        }
    }

    fn explicit_reader(&self, format: &str) -> Option<Box<dyn ArchiveProvider>> {
        let explicit = StreamFormat::ALL
            .into_iter()
            .find(|candidate| candidate.explicit_only() && candidate.id() == format)?;
        Some(Box::new(Self {
            explicit: Some(explicit),
        }))
    }

    fn recognizes(&self, prefix: &[u8]) -> bool {
        StreamFormat::from_signature(prefix).is_some()
    }

    fn recognizes_name(&self, name: &str, prefix: &[u8]) -> bool {
        StreamFormat::from_name(name, prefix).is_some()
    }

    fn recognized_format(&self, name: &str, prefix: &[u8]) -> Option<String> {
        StreamFormat::detect(name, prefix).map(|format| format.id().to_owned())
    }

    /// Decode the start of the stream, so detection can offer a TAR inside
    /// it as a TAR. A start that does not decode leaves the file a stream,
    /// whose own open and reads report the damage.
    fn meters_reads(&self) -> bool {
        true
    }

    fn decoded_prefix(
        &self,
        name: &str,
        prefix: &[u8],
        input: &mut dyn Read,
        limit: usize,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Option<Vec<u8>>, ArchiveError> {
        let Some(format) = StreamFormat::detect(name, prefix) else {
            return Ok(None);
        };
        let mut sink = Prefix {
            bytes: Vec::with_capacity(limit),
            limit,
        };
        let result = decode_with(
            format,
            input,
            &mut sink,
            &DecodeBudget {
                // The sink stops the decode at `limit` bytes; a decoder
                // writes at most a chunk at a time, so the bound is never
                // met first, and it keeps an LZMA window to the prefix.
                max_output: limit as u64 + super::decode::CHUNK as u64,
                output_limit: "decoded prefix bytes",
                max_input: limits.max_read_bytes,
                input_limit: "format detection input bytes",
                deadline: Instant::now().checked_add(limits.operation_timeout),
                time_limit: "format detection time",
                cancel,
                memory: limits.decoder_memory,
                recorded_size: None,
            },
            None,
            None,
            &mut |_| {},
        );
        match result {
            Err(super::StreamFailure::Cancelled) => Err(ArchiveError::Cancelled),
            // An open the user started needs the memory to look inside at
            // all: say so, rather than open the file as a stream of unknown
            // content. Background work opens it as a stream, as before.
            Err(failure @ super::StreamFailure::Memory { limit, .. })
                if !matches!(limit, super::super::MemoryLimit::Background { .. }) =>
            {
                Err(failure.into())
            }
            // A complete short payload, or the sink saying it has enough.
            _ if sink.bytes.len() == limit || result.is_ok() => Ok(Some(sink.bytes)),
            // What cannot be read is not a stream of unknown content.
            Err(failure @ super::StreamFailure::Io { .. }) => Err(failure.into()),
            _ => Ok(None),
        }
    }

    fn open(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&super::super::ArchivePassword>,
    ) -> Result<OpenedArchive, ArchiveError> {
        let progress = OpenProgressSink::default();
        self.open_with_progress(source, policy, limits, cancel, password, &progress)
    }

    /// Reads the stream's facts. A gzip header has no set length, so a long
    /// one reports the bytes read as it goes.
    fn open_with_progress(
        &self,
        source: ProviderSource,
        _policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        // Single-file streams are never encrypted.
        _password: Option<&super::super::ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        self.open_stream(source, None, limits, cancel, progress, None)
    }

    fn reads_sets(&self) -> bool {
        true
    }

    fn open_set(
        &self,
        mut selected: ProviderSource,
        set: Arc<dyn ReadSource>,
        meter: &ReadMeter,
        _policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _password: Option<&super::super::ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        selected.meter = meter.clone();
        self.open_stream(selected, Some(set), limits, cancel, progress, None)
    }

    /// The file the user selected may name a Zstandard dictionary, which
    /// the user chooses (#380). An entry of another archive has no files
    /// beside it, so a frame there that needs one fails when it is read.
    fn open_with_sidecars(
        &self,
        source: ProviderSource,
        placement: ArchivePlacement,
        sidecars: Option<&SidecarAccess>,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&super::super::ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<Option<OpenedArchive>, ArchiveError> {
        match placement {
            ArchivePlacement::AfterProgram { .. } => self.open_after_program_with_progress(
                source, policy, limits, cancel, password, progress,
            ),
            ArchivePlacement::Whole => self
                .open_stream(source, None, limits, cancel, progress, sidecars)
                .map(Some),
        }
    }
}

impl StreamProvider {
    /// Open the stream in the file of `source`, or in `set`, whose first
    /// file that is.
    fn open_stream(
        &self,
        source: ProviderSource,
        set: Option<Arc<dyn ReadSource>>,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        progress: &OpenProgressSink,
        sidecars: Option<&SidecarAccess>,
    ) -> Result<OpenedArchive, ArchiveError> {
        let ProviderSource {
            path,
            file: pinned,
            meter,
        } = source;
        let identity = Handle::from_file(pinned.try_clone()?)?;
        let (mut file, stamp) = match &set {
            Some(set) => (SourceFile::set(set), Stamp::of_set(set)),
            None => (pinned.try_clone()?.into(), Stamp::of(&pinned)?),
        };
        let mut head = Vec::new();
        if self.explicit.is_none() {
            (&mut file).take(HEAD_BYTES).read_to_end(&mut head)?;
            meter.add(head.len() as u64);
            file.rewind()?;
        }
        let mut counted = Counted {
            inner: &mut file,
            count: head.len() as u64,
            meter: &meter,
        };
        let name = split::joined_name(&path)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let format = self
            .explicit
            .or_else(|| StreamFormat::detect(&name, &head))
            .ok_or_else(|| {
                ArchiveError::Unsupported("not a recognized compressed stream".into())
            })?;
        let facts = read_facts(
            format,
            &mut counted,
            &DecodeBudget {
                max_output: 0,
                output_limit: "stream header output bytes",
                max_input: limits.max_read_bytes,
                input_limit: "stream header input bytes",
                deadline: Instant::now().checked_add(limits.operation_timeout),
                time_limit: "stream header time",
                cancel,
                memory: limits.decoder_memory,
                recorded_size: None,
            },
            &mut |bytes| {
                progress.report(OpenProgress::bytes(
                    OpenPhase::Reading,
                    bytes,
                    Some(stamp.length),
                ));
            },
        )?;
        let format = facts.format;
        let opened_read = counted.count;
        // ArcForge Unpacker Free decodes no Zstandard, so it asks for no
        // dictionary.
        let zstd_dictionary = match (format, sidecars) {
            (StreamFormat::Zstd, Some(access)) if cfg!(not(arcforge_variant = "unpacker-free")) => {
                match first_dictionary_id(&head) {
                    Some(id) => Some(chosen_dictionary(access, id, cancel)?),
                    None => None,
                }
            }
            _ => None,
        };
        let display = match format {
            StreamFormat::Gzip => packed_game_name(&name, &head[..]),
            StreamFormat::Szdd => szdd_name(&name, &head),
            _ => None,
        };
        let display = display.unwrap_or_else(|| format.payload_name(&path));
        let name_hex = hex(display.as_bytes());
        let entry = ArchiveEntry {
            id: 0,
            name: NameResolution {
                display,
                encoding: None,
                provenance: NameProvenance::SourceName,
                state: NameState::Resolved,
                diagnostics: Vec::new(),
                candidates: Vec::new(),
                selected_candidate: None,
            },
            raw_name_hex: name_hex.clone(),
            raw_extra_hex: String::new(),
            raw_comment_hex: String::new(),
            flags: 0,
            raw_local_name_hex: name_hex,
            raw_local_extra_hex: String::new(),
            local_flags: 0,
            compressed_size: stamp.length,
            size: facts.size.unwrap_or(0),
            compression_method: 0,
            crc32: facts.crc32.unwrap_or(0),
            kind: EntryKind::File,
            unix_mode: None,
            posix_permissions: None,
            is_directory: false,
            encrypted: false,
            local_header_offset: 0,
            modified: facts.stored_modified.and_then(utc_text),
            modified_time: ModifiedTime {
                utc_seconds: facts.stored_modified,
                dos_seconds: None,
            },
            warnings: Vec::new(),
            container: EntryFacts {
                size: facts.size,
                packed_size: Some(stamp.length),
                checksums: facts.crc32.map(EntryChecksum::crc32).into_iter().collect(),
                codec: Some(format.codec().into()),
            },
            link: None,
        };
        let mut revision = Sha256::new();
        revision.update(format.id());
        revision.update(stamp.length.to_le_bytes());
        if let Some(modified) = stamp
            .modified
            .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
        {
            revision.update(modified.as_nanos().to_le_bytes());
        }
        revision.update(&head);
        if let Some(dictionary) = &zstd_dictionary {
            revision.update(Sha256::digest(dictionary.bytes()));
        }
        Ok(OpenedArchive {
            format: format.id().into(),
            metadata_revision: hex(&revision.finalize()),
            contents: ArchiveContents {
                entries: vec![entry],
                compressed_size: stamp.length,
                uncompressed_size: facts.size.unwrap_or(0),
                comment_hex: String::new(),
                warnings: facts.warning.iter().cloned().collect(),
            },
            disabled: Vec::new(),
            session: Arc::new(StreamSession {
                path,
                pinned,
                set,
                identity,
                stamp,
                facts,
                opened_read,
                declared_memory: Mutex::new(None),
                trailing: Mutex::new(None),
                zstd_dictionary,
            }),
        })
    }
}

/// The dictionary ID the first Zstandard frame in `head` names, after any
/// skippable frames that end within it.
fn first_dictionary_id(head: &[u8]) -> Option<u32> {
    let mut at = 0_usize;
    loop {
        let magic = u32::from_le_bytes(head.get(at..at.checked_add(4)?)?.try_into().ok()?);
        if (0x184d_2a50..=0x184d_2a5f).contains(&magic) {
            let length = u32::from_le_bytes(head.get(at + 4..at.checked_add(8)?)?.try_into().ok()?);
            at = at
                .checked_add(8)?
                .checked_add(usize::try_from(length).ok()?)?;
            continue;
        }
        return ZstdFrame::parse(head.get(at..)?)?.dictionary_id;
    }
}

/// The dictionary `id` from the file the user chose for it, read whole and
/// checked. Until a file is chosen, the open fails with a refusal the user
/// answers by choosing one; a chosen file that is not that dictionary is
/// refused the same way, so another can be chosen.
fn chosen_dictionary(
    access: &SidecarAccess,
    id: u32,
    cancel: &CancellationToken,
) -> Result<ZstdDictionary, ArchiveError> {
    let kind = SidecarKind::Dictionary { id };
    let reference = SidecarReference::Stored(format!("dictionary {id}"));
    let resolved = access.resolver.resolve(
        &SidecarRequest {
            kind,
            reference: reference.clone(),
            chain: &[access.selected],
            expect: None,
        },
        &access.budget,
    )?;
    let refuse = |problem: String| ArchiveError::SidecarDenied {
        kind: kind.label(),
        reference: reference.display(),
        reason: format!("the chosen file “{}” {problem}", resolved.path.display()),
        selectable: true,
        native: Box::new(reference.native()),
    };
    let source = resolved.source();
    let length = source.len();
    if length > ZstdDictionary::MAX_BYTES {
        return Err(refuse(format!(
            "is larger than the {} MiB a dictionary may have",
            ZstdDictionary::MAX_BYTES >> 20
        )));
    }
    let mut bytes = vec![0; length as usize];
    let mut filled = 0;
    while filled < bytes.len() {
        cancel.check()?;
        let read = source.read_at(filled as u64, &mut bytes[filled..])?;
        if read == 0 {
            return Err(ArchiveError::SourceChanged);
        }
        filled += read;
    }
    ZstdDictionary::check(bytes, id).map_err(refuse)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn utc_text(seconds: i64) -> Option<String> {
    let time = jiff::Timestamp::from_second(seconds).ok()?;
    Some(time.strftime("%Y-%m-%d %H:%M:%S").to_string())
}

/// Keeps the first `limit` decoded bytes, then stops the decode.
struct Prefix {
    bytes: Vec<u8>,
    limit: usize,
}

impl Write for Prefix {
    fn write(&mut self, chunk: &[u8]) -> std::io::Result<usize> {
        let room = self.limit - self.bytes.len();
        if room == 0 {
            return Err(std::io::Error::other("enough decoded bytes to recognize"));
        }
        let taken = chunk.len().min(room);
        self.bytes.extend_from_slice(&chunk[..taken]);
        Ok(taken)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The file as it was opened, to notice a change before reading it again.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Stamp {
    length: u64,
    modified: Option<SystemTime>,
}

impl Stamp {
    fn of(file: &File) -> Result<Self, ArchiveError> {
        let metadata = file.metadata()?;
        Ok(Self {
            length: metadata.len(),
            modified: metadata.modified().ok(),
        })
    }

    fn of_set(set: &Arc<dyn ReadSource>) -> Self {
        Self {
            length: set.len(),
            modified: set.joined_modified(),
        }
    }
}

/// Counts what a decode read, so a failed decode still spends its budget.
struct Counted<'a> {
    inner: &'a mut SourceFile,
    count: u64,
    /// The source's meter, which gets each read as it is made.
    meter: &'a ReadMeter,
}

impl Read for Counted<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = self.inner.read(buffer)?;
        self.count += count as u64;
        self.meter.add(count as u64);
        Ok(count)
    }
}

impl Seek for Counted<'_> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.inner.seek(position)
    }
}

#[derive(Debug)]
struct StreamSession {
    path: PathBuf,
    /// Keeps the opened source available for stamp checks and metadata.
    pinned: File,
    /// The files that hold the stream, read where they are. `pinned` is the
    /// one of them that was opened.
    set: Option<Arc<dyn ReadSource>>,
    identity: Handle,
    stamp: Stamp,
    facts: StreamFacts,
    /// Bytes of the file the open read.
    opened_read: u64,
    /// What the walk over every member's headers found the parts declare
    /// ([`super::decode::declared_memory`]), cached after the first
    /// successful walk. `Some(None)` records a walk that could not follow
    /// the stream.
    declared_memory: Mutex<Option<Option<u64>>>,
    /// Where data that is no part of the stream follows it, once a decode
    /// found some.
    trailing: Mutex<Option<u64>>,
    /// The Zstandard dictionary the user chose for the first frame.
    zstd_dictionary: Option<ZstdDictionary>,
}

impl StreamSession {
    /// The most memory decoding the whole stream takes under `budget`, as
    /// the decoder checks each member, lzip member, XZ block and
    /// Zstandard frame when it starts. Use the cached header walk, or the
    /// first member's facts where the walk cannot follow the stream.
    fn memory_needed(
        &self,
        budget: &DecodeBudget<'_>,
        bytes_read: &mut u64,
    ) -> Result<Option<u64>, ArchiveError> {
        Ok(self
            .memory_layout(budget, bytes_read)?
            .map(|declared| budget.memory_for(self.facts.format, declared))
            .or(self.facts.decoder_memory))
    }

    fn memory_layout(
        &self,
        budget: &DecodeBudget<'_>,
        bytes_read: &mut u64,
    ) -> Result<Option<u64>, ArchiveError> {
        if self.facts.dictionary_window.is_some() {
            return Ok(self.facts.dictionary_window);
        }
        let cached = *self
            .declared_memory
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(declared) = cached {
            return Ok(declared);
        }
        // A cold lookup can read a slow source. Keep that read outside the
        // cache lock so a retry can do its own checked walk.
        let mut file = self.open_checked_reader()?;
        let declared = super::decode::declared_memory(
            self.facts.format,
            &mut file,
            budget,
            bytes_read,
            super::XzWindows::Bounded,
        );
        self.check_unchanged(&file)?;
        let declared = declared?;
        Ok(*self
            .declared_memory
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_or_insert(declared))
    }

    /// Each operation needs its own cursor. Duplicating the pinned handle
    /// would share its seek position, so reopen and check identity before
    /// the operation reads any bytes.
    fn open_checked_reader(&self) -> Result<SourceFile, ArchiveError> {
        if let Some(set) = &self.set {
            set.check_unchanged()?;
            return Ok(SourceFile::set(set));
        }
        let file = open_regular(&self.path)
            .map_err(|error| super::super::source::look_failed(&self.path, true, error))?;
        let identity = file.try_clone().and_then(Handle::from_file)?;
        if Stamp::of(&file)? != self.stamp || identity != self.identity {
            return Err(ArchiveError::SourceChanged);
        }
        Ok(file.into())
    }

    /// The file the operation read is unchanged, and the path still names
    /// the source this document opened.
    fn check_unchanged(&self, held: &SourceFile) -> Result<(), ArchiveError> {
        if let SourceFile::One(file) = held {
            self.check_pinned(file)
        } else {
            self.open_checked_reader().map(drop)
        }
    }

    fn check_pinned(&self, held: &File) -> Result<(), ArchiveError> {
        if self.set.is_none() && Stamp::of(held)? != self.stamp {
            return Err(ArchiveError::SourceChanged);
        }
        self.open_checked_reader().map(drop)
    }

    fn trailing(&self) -> Option<u64> {
        *self.trailing.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn entry(&self, id: EntryId) -> Result<(), ArchiveError> {
        if id == 0 {
            Ok(())
        } else {
            Err(ArchiveError::EntryNotFound(id))
        }
    }

    /// Decode the whole stream into `sink`. Returns the result and the
    /// bytes read, which count against the caller's budget either way.
    fn decode(
        &self,
        sink: &mut dyn Write,
        budget: &DecodeBudget<'_>,
        progress: &mut dyn FnMut(u64),
    ) -> (Result<Decoded, ArchiveError>, u64) {
        let mut layout_bytes = 0;
        let dictionary_window =
            if matches!(self.facts.format, StreamFormat::Lzip | StreamFormat::Xz) {
                match self.memory_layout(budget, &mut layout_bytes) {
                    Ok(window) => window,
                    Err(error) => return (Err(error), layout_bytes),
                }
            } else {
                None
            };
        let mut file = match self.open_checked_reader() {
            Ok(file) => file,
            Err(error) => return (Err(error), layout_bytes),
        };
        let meter = ReadMeter::default();
        let mut counted = Counted {
            inner: &mut file,
            count: 0,
            meter: &meter,
        };
        let result = decode_with(
            self.facts.format,
            &mut counted,
            sink,
            &DecodeBudget {
                max_input: budget.max_input.saturating_sub(layout_bytes),
                ..*budget
            },
            dictionary_window,
            self.zstd_dictionary.as_ref(),
            progress,
        );
        let read = layout_bytes.saturating_add(counted.count);
        let result = match (self.check_unchanged(&file), result) {
            // A failure of the source says nothing about the stream.
            (Err(source), _) => Err(source),
            (Ok(()), Err(failure)) => Err(failure.into()),
            (Ok(()), Ok(decoded)) => {
                *self.trailing.lock().unwrap_or_else(PoisonError::into_inner) = decoded.trailing;
                Ok(decoded)
            }
        };
        (result, read)
    }
}

/// A size as Info shows it: whole KiB or MiB where it divides evenly.
fn size_text(bytes: u64) -> String {
    const MIB: u64 = 1024 * 1024;
    if bytes >= MIB && bytes.is_multiple_of(MIB) {
        format!("{} MiB", bytes / MIB)
    } else if bytes >= 1024 && bytes.is_multiple_of(1024) {
        format!("{} KiB", bytes / 1024)
    } else {
        format!("{bytes} bytes")
    }
}

impl StreamSession {
    fn format_details(&self) -> Vec<FormatDetail> {
        let facts = &self.facts;
        let mut details = Vec::new();
        let mut push = |label, value: String| details.push(FormatDetail::new(label, value));
        if let Some(name) = &facts.stored_name {
            push("Stored name", name.clone());
        }
        if let Some(time) = facts.stored_modified.and_then(utc_text) {
            push("Stored time", format!("{time} UTC"));
        }
        if let Some(comment) = &facts.stored_comment {
            push("Header comment", comment.clone());
        }
        push("Check", facts.check.unwrap_or("None").to_owned());
        if let Some(window) = facts.window_bytes {
            match facts.format {
                StreamFormat::Compress => {
                    push("Largest code", format!("{} bits", window.trailing_zeros()));
                }
                StreamFormat::Bzip2 => push("Block size", format!("{window} bytes")),
                StreamFormat::Lz4 | StreamFormat::Lzop => {
                    push("Block size", size_text(window));
                }
                StreamFormat::LzmaAlone | StreamFormat::Lzip | StreamFormat::Lzma2Raw => {
                    push("Dictionary", size_text(window));
                }
                _ => push("Window", size_text(window)),
            }
        }
        if let Some(members) = facts.members {
            push("Members", members.to_string());
        }
        if let Some(dictionary) = &self.zstd_dictionary {
            push("Dictionary ID", dictionary.id().to_string());
        }
        details
    }
}

impl ArchiveSession for StreamSession {
    fn hold_file(&mut self, file: File) -> Result<(), ArchiveError> {
        self.identity = Handle::from_file(file.try_clone()?)?;
        self.pinned = file;
        Ok(())
    }

    fn bytes_read_opening(&self) -> Option<u64> {
        Some(self.opened_read)
    }

    fn has_format_header_comment(&self) -> bool {
        self.facts
            .stored_comment
            .as_ref()
            .is_some_and(|comment| !comment.is_empty())
    }

    fn metadata_properties(&self, entry: Option<EntryId>) -> ProviderMetadataProperties {
        ProviderMetadataProperties {
            // None of these formats can encrypt anything.
            header_encrypted: entry.is_none().then_some(false),
            volume_count: entry.is_none().then_some(1),
            decoded_comment: None,
            comment_encoding: None,
            format_details: if entry.is_none() {
                self.format_details()
            } else {
                Vec::new()
            },
        }
    }

    fn verify_metadata(
        &self,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        cancel.check()?;
        let mut file = self.open_checked_reader()?;
        let facts = read_facts(
            self.facts.format,
            &mut file,
            &DecodeBudget {
                max_output: 0,
                output_limit: "stream header output bytes",
                max_input: limits.max_read_bytes,
                input_limit: "stream header input bytes",
                deadline: Instant::now().checked_add(limits.operation_timeout),
                time_limit: "stream header time",
                cancel,
                memory: limits.decoder_memory,
                recorded_size: None,
            },
            &mut |_| {},
        )?;
        if facts != self.facts {
            return Err(ArchiveError::SourceChanged);
        }
        self.check_unchanged(&file)
    }

    fn check_entry(&self, _access: EntryAccess, id: EntryId) -> Result<(), ArchiveError> {
        self.entry(id)
    }

    /// A disk image that lost its end starts with a complete bzip2 or XZ
    /// stream, so it is opened as one. The data behind it is a part of the
    /// other format that nothing here reads.
    fn damage(&self) -> Option<String> {
        self.trailing()?;
        let extension = self.path.extension()?.to_str()?;
        (StreamFormat::of_suffix(extension).is_none()
            && super::super::support::opens_extension(extension))
        .then(|| {
            format!(
                "it has the name of a “.{extension}” file, but only the {} at its start can be read",
                self.facts.format.label()
            )
        })
    }

    fn unlisted_part(&self) -> Option<String> {
        self.trailing()
            .map(|_| "the file also holds data that is not part of the stream".into())
    }

    fn found_while_reading(&self) -> Vec<String> {
        let trailing = self.trailing().map(|at| {
            format!(
                "Data that is not part of the {} follows it at byte {at}. It was left out.",
                self.facts.format.label()
            )
        });
        self.facts
            .warning
            .clone()
            .into_iter()
            .chain(trailing)
            .collect()
    }

    fn preview(
        &self,
        entry: EntryId,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, ArchiveError> {
        self.preview_with_integrity(entry, policy, limits, cancel, &OpenProgressSink::default())
            .map(|(bytes, _)| bytes)
    }

    fn preview_with_integrity(
        &self,
        entry: EntryId,
        _policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _progress: &OpenProgressSink,
    ) -> Result<(Vec<u8>, bool), ArchiveError> {
        self.entry(entry)?;
        if let Some(size) = self.facts.size
            && size > limits.max_preview_bytes
        {
            return Err(ArchiveError::LimitExceeded(format!(
                "entry needs {size} bytes; whole-entry preview limit is {} bytes",
                limits.max_preview_bytes
            )));
        }
        let output_limit = format!(
            "the decompressed file is larger than the whole-entry preview limit of {} bytes",
            limits.max_preview_bytes
        );
        let mut bytes = Vec::new();
        let (result, _) = self.decode(
            &mut bytes,
            &DecodeBudget {
                max_output: limits.max_preview_bytes,
                output_limit: &output_limit,
                max_input: limits
                    .max_preview_compressed_bytes
                    .min(limits.max_read_bytes),
                input_limit: "compressed preview input bytes",
                deadline: Instant::now().checked_add(limits.operation_timeout),
                time_limit: "preview time",
                cancel,
                memory: limits.decoder_memory,
                recorded_size: self.facts.size,
            },
            &mut |_| {},
        );
        let decoded = result?;
        cancel.check()?;
        Ok((bytes, decoded.checked))
    }

    fn begin_stream<'a>(
        &'a self,
        _policy: &'a FilenamePolicy,
        limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<ArchiveStream<'a>, ArchiveError> {
        cancel.check()?;
        self.check_pinned(&self.pinned)?;
        Ok(Box::new(StreamEntries {
            session: self,
            limits: limits.clone(),
            budget: limits.max_read_bytes,
            cancel: cancel.clone(),
            started: Instant::now(),
            totals: StreamTotals::default(),
            failure: None,
        }))
    }
}

struct StreamEntries<'a> {
    session: &'a StreamSession,
    limits: StreamLimits,
    budget: u64,
    cancel: CancellationToken,
    started: Instant,
    totals: StreamTotals,
    failure: Option<ArchiveError>,
}

impl StreamEntries<'_> {
    fn check(&self) -> Result<(), ArchiveError> {
        if let Some(error) = &self.failure {
            return Err(error.clone());
        }
        self.cancel.check()?;
        if self.started.elapsed() >= self.limits.operation_timeout {
            return Err(ArchiveError::LimitExceeded("extraction time".into()));
        }
        Ok(())
    }

    fn poison<T>(&mut self, result: Result<T, ArchiveError>) -> Result<T, ArchiveError> {
        if let Err(error) = &result {
            self.failure = Some(error.clone());
        }
        result
    }

    /// The most the next entry may write, and the limit that names it.
    fn output_bound(&self) -> (u64, &'static str) {
        let left = self
            .limits
            .max_total_bytes
            .saturating_sub(self.totals.bytes_written);
        if self.limits.max_entry_bytes <= left {
            (
                self.limits.max_entry_bytes,
                "per-entry streamed output bytes",
            )
        } else {
            (left, "cumulative streamed output bytes")
        }
    }

    fn known_size_fits(&self) -> Result<(), ArchiveError> {
        if let Some(size) = self.session.facts.size {
            if size > self.limits.max_entry_bytes {
                return Err(ArchiveError::LimitExceeded(
                    "per-entry streamed output bytes".into(),
                ));
            }
            if self
                .totals
                .bytes_written
                .checked_add(size)
                .is_none_or(|total| total > self.limits.max_total_bytes)
            {
                return Err(ArchiveError::LimitExceeded(
                    "cumulative streamed output bytes".into(),
                ));
            }
        }
        Ok(())
    }

    fn read(
        &mut self,
        entry: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        self.check()?;
        self.session.entry(entry)?;
        if self.totals.entries >= self.limits.max_entries {
            return Err(ArchiveError::LimitExceeded("streamed entry count".into()));
        }
        self.known_size_fits()?;
        let (max_output, output_limit) = self.output_bound();
        let before = self.totals.bytes_written;
        let entry_size = self.session.facts.size.unwrap_or(0);
        let mut partial = 0;
        let (result, read) = self.session.decode(
            sink,
            &DecodeBudget {
                max_output,
                output_limit,
                max_input: self.budget,
                input_limit: "entry input bytes",
                // Extraction and testing share their time budget with ZIP:
                // the shared job checks it between entries, and this stops
                // a long decode at the same time instead of after it.
                deadline: self.limits.deadline(self.started),
                time_limit: "extraction time",
                cancel: &self.cancel,
                memory: self.limits.decoder_memory,
                recorded_size: self.session.facts.size,
            },
            &mut |written| {
                partial = written;
                progress(StreamProgress {
                    entry_id: entry,
                    bytes_discarded: 0,
                    entry_bytes_written: written,
                    total_bytes_written: before + written,
                    entry_size,
                });
            },
        );
        self.budget = self.budget.saturating_sub(read);
        self.totals.bytes_read = self.limits.max_read_bytes - self.budget;
        let decoded = match result {
            Ok(decoded) => decoded,
            Err(error) => {
                self.totals.bytes_written += partial;
                return Err(error);
            }
        };
        self.totals.bytes_written += decoded.bytes;
        self.totals.entries += 1;
        Ok(StreamedEntry {
            entry_id: entry,
            bytes_written: decoded.bytes,
            crc32_verified: decoded.checked,
        })
    }
}

impl EntryStream for StreamEntries<'_> {
    fn preflight_entries(
        &mut self,
        entries: &mut dyn Iterator<Item = EntryId>,
    ) -> Result<(), ArchiveError> {
        let result = (|| {
            self.check()?;
            let mut count = 0_u64;
            for id in entries {
                self.session.entry(id)?;
                count += 1;
            }
            if count > self.limits.max_entries {
                return Err(ArchiveError::LimitExceeded("extraction entries".into()));
            }
            // Every member's dictionary or window, checked before the
            // caller creates anything, as the decoder checks each when it
            // starts. Where the members cannot be walked, the first one's;
            // a later one is then checked when it starts.
            if count > 0 {
                let (max_output, _) = self.output_bound();
                let budget = DecodeBudget {
                    max_output,
                    output_limit: "",
                    max_input: self.budget,
                    input_limit: "entry input bytes",
                    deadline: self.limits.deadline(self.started),
                    time_limit: "extraction time",
                    cancel: &self.cancel,
                    memory: self.limits.decoder_memory,
                    recorded_size: self.session.facts.size,
                };
                let mut read = 0;
                let needed = self.session.memory_needed(&budget, &mut read);
                self.budget = self.budget.saturating_sub(read);
                self.totals.bytes_read = self.limits.max_read_bytes - self.budget;
                if let Some(needed) = needed? {
                    self.limits.decoder_memory.check(needed)?;
                }
            }
            self.known_size_fits()
        })();
        self.poison(result)
    }

    fn copy_entry(
        &mut self,
        entry: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        let result = self.read(entry, sink, progress);
        self.poison(result)
    }

    fn resume_after_entry_error(&mut self) -> bool {
        if !matches!(self.failure, Some(ArchiveError::InvalidArchive(_))) {
            return false;
        }
        self.failure = None;
        true
    }

    fn totals(&self) -> StreamTotals {
        self.totals
    }

    fn download_mark(&self) -> Result<Option<DownloadMark>, ArchiveError> {
        Ok(DownloadMark::read(
            &self.session.pinned,
            &self.session.path,
        )?)
    }

    fn finish(self: Box<Self>) -> Result<StreamTotals, ArchiveError> {
        self.check()?;
        self.session.check_pinned(&self.session.pinned)?;
        Ok(self.totals)
    }
}
