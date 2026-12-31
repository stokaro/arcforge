//! Provider selection and operation dispatch shared by the frontend entry points.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::fmt::{self, Write as _};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use super::source_files::SourceFiles;
use super::{
    ArchiveCapabilities, ArchiveCapability, ArchiveEdits, ArchiveEntry, ArchiveError,
    ArchiveLimits, ArchivePassword, ArchiveSnapshot, CancellationToken, CommentChoice,
    DownloadMark, EditReport, EntryId, EntryPreview, EntryPreviewPayload, EntryPreviewRange,
    FilenamePolicy, MissingSource, OpenProgressSink, PasswordStatus, ProviderDescriptor,
    Publication, Renames, ReviewRewrite, RewriteMetadataPreview, SavedArchive, SkipReason,
    StreamLimits, StreamProgress, StreamTotals, StreamedEntry, Utf8Conversions, Utf8EntryMetadata,
    WorkProgressSink,
};
use crate::level::Level;
use crate::{BuildVariant, EditionFeature};

static SNAPSHOT_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// An authorized regular file and its absolute native path. The selected
/// provider receives the same open handle from which detection read its prefix.
pub struct ProviderSource {
    pub path: PathBuf,
    pub file: File,
    /// Where a provider that meters its reads adds every byte it reads from
    /// `file` while it opens, as it reads it.
    pub meter: super::source::ReadMeter,
}

impl ProviderSource {
    pub(super) fn open(path: &Path) -> Result<Self, ArchiveError> {
        fn require_file(metadata: fs::Metadata) -> Result<(), ArchiveError> {
            if metadata.is_file() {
                Ok(())
            } else {
                Err(ArchiveError::Unsupported(
                    "source is not a regular file".into(),
                ))
            }
        }
        #[cfg(windows)]
        let path = if path.is_absolute() {
            path.to_owned()
        } else {
            std::path::absolute(path)?
        };
        #[cfg(not(windows))]
        let path = if path.is_absolute() {
            path.to_owned()
        } else {
            std::env::current_dir()?.join(path)
        };
        require_file(fs::metadata(&path)?)?;
        let file = super::source::open_for_reading(&path, true)?;
        require_file(file.metadata()?)?;
        Ok(Self::new(path, file))
    }

    /// `file` at `path`, with a meter of its own.
    pub fn new(path: PathBuf, file: File) -> Self {
        Self {
            path,
            file,
            meter: super::source::ReadMeter::default(),
        }
    }
}

/// Metadata carried by an adapter. Entry IDs are dense snapshot-local ordinals.
#[derive(Debug)]
pub struct ArchiveContents {
    pub entries: Vec<ArchiveEntry>,
    pub compressed_size: u64,
    pub uncompressed_size: u64,
    pub comment_hex: String,
    pub warnings: Vec<String>,
}

pub struct OpenedArchive {
    pub format: String,
    pub metadata_revision: String,
    pub contents: ArchiveContents,
    pub disabled: Vec<ArchiveCapability>,
    pub session: Arc<dyn ArchiveSession>,
}

/// A provider-verified, published copy with the capabilities of the written variant.
#[derive(Debug)]
pub struct WrittenArchive {
    pub report: EditReport,
    pub metadata_revision: String,
    pub contents: ArchiveContents,
    pub policy: FilenamePolicy,
    pub capabilities: ArchiveCapabilities,
    pub session: Arc<dyn ArchiveSession>,
}

/// [`ArchiveSession::hold_file`] for the session of a document that the
/// writer has not given to anyone yet.
pub(super) fn hold_published(
    session: &mut Arc<dyn ArchiveSession>,
    file: fs::File,
) -> Result<(), ArchiveError> {
    match Arc::get_mut(session) {
        Some(session) => session.hold_file(file),
        None => Err(ArchiveError::Unsupported(
            "the new document is in use already".into(),
        )),
    }
}

/// How much a signature counts when the source has more than one. Only the
/// matches of the highest rank stay.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum SignatureRank {
    /// A line of text that a file of any other format can hold.
    Weak,
    Usual,
    /// An envelope around one file. A trailer at the end belongs to that
    /// file.
    Envelope,
}

/// One positional header check for a signature that falls outside the
/// initial prefix. The detector bounds the amount read and charges it to
/// the same traversal as the prefix.
pub struct SignatureProbe {
    pub offset: u64,
    pub length: usize,
    /// Identify the actual variant at the requested offset. The initial
    /// prefix alone need not contain any format-specific bytes.
    pub identify: fn(&[u8]) -> Option<&'static str>,
}

/// Another view of a whole recognized source, such as its original bytes.
/// Its reader only becomes available after identification, unlike a
/// headerless stream.
pub struct SourceView {
    pub format: &'static str,
    pub evidence: &'static str,
    pub reader: fn() -> Box<dyn ArchiveProvider>,
    /// Whether the source has anything for this view to show. A view
    /// without a check is always offered.
    pub check: Option<ViewCheck>,
}

/// Look for what a [`SourceView`] shows, from headers alone and within the
/// limits. Every byte read is added to the meter. A failed check leaves the
/// view out: opening the source itself reports the damage.
pub type ViewCheck = fn(
    std::sync::Arc<dyn super::source::ReadSource>,
    &super::source::ReadMeter,
    &ArchiveLimits,
    &CancellationToken,
) -> Result<bool, ArchiveError>;

/// Trusted in-process adapter interface. A future external provider can sit
/// behind an adapter implementing this contract. Rust trait objects stay here.
pub trait ArchiveProvider: Send + Sync {
    fn descriptor(&self) -> ProviderDescriptor;

    /// A one-open adapter for an explicitly selected format that cannot be
    /// recognized. Only exact registered format IDs qualify. Ordinary
    /// formats must still appear among the interpretations of the source.
    fn explicit_reader(&self, _format: &str) -> Option<Box<dyn ArchiveProvider>> {
        None
    }

    /// Separate ways to inspect the whole source of a recognized `format`.
    fn views(&self, _format: &str) -> Vec<SourceView> {
        Vec::new()
    }

    /// Which format opens by default for a source that has several at once,
    /// such as a disc with two file systems, when the signatures alone do not
    /// decide. `format` is the one that they give. Every byte read is added to
    /// the meter.
    fn settle(
        &self,
        _format: &'static str,
        _source: &Arc<dyn super::source::ReadSource>,
        _meter: &super::source::ReadMeter,
        _limits: &ArchiveLimits,
        _cancel: &CancellationToken,
    ) -> Result<Option<&'static str>, ArchiveError> {
        Ok(None)
    }

    /// Recognition from at most 512 source bytes. Full validation belongs to open.
    fn recognizes(&self, prefix: &[u8]) -> bool;

    /// A container trailer can identify a wrapper before its guest's
    /// boot sector. The detector first bounds this read to the source.
    fn trailer_signature(&self, _length: u64) -> Option<SignatureProbe> {
        None
    }

    /// A recognized container may start with a compressed chunk. Its
    /// signature does not identify a stream spanning the entire source.
    fn embeds_first_stream(&self, _trailer_format: &str) -> bool {
        false
    }

    /// How much the match of a source that starts with `prefix` counts
    /// beside the matches of other providers.
    fn signature_rank(&self, _prefix: &[u8]) -> SignatureRank {
        SignatureRank::Usual
    }

    /// An additional signature check, for example after a long DOS stub.
    fn signature_at(&self, _prefix: &[u8]) -> Option<SignatureProbe> {
        None
    }

    /// Several signature checks in order; a later match takes precedence.
    fn signatures_at(&self, prefix: &[u8]) -> Vec<SignatureProbe> {
        self.signature_at(prefix).into_iter().collect()
    }

    /// A recognized program with no section table can still contain a
    /// checked archive. Keep the explicit outer choice and its diagnostics.
    fn prefer_embedded_archive(&self, _prefix: &[u8]) -> bool {
        false
    }

    /// Recognition of a format without a signature from the file's name and
    /// its first bytes. Consulted only when no provider recognizes the
    /// content, so a signature always wins over a suffix.
    fn recognizes_name(&self, _name: &str, _prefix: &[u8]) -> bool {
        false
    }

    /// The format of a file without a signature whose whole index fits it.
    /// Consulted only when no provider recognizes the content, and before
    /// [`Self::recognizes_name`]. It runs for every file without a
    /// signature, so `prefix` has to rule out nearly all of them before
    /// more of `source` is read.
    fn recognizes_index(
        &self,
        _name: &str,
        _prefix: &[u8],
        _source: &Arc<dyn super::source::ReadSource>,
        _meter: &super::source::ReadMeter,
        _limits: &ArchiveLimits,
        _cancel: &CancellationToken,
    ) -> Result<Option<&'static str>, ArchiveError> {
        Ok(None)
    }

    /// Whether the archive may follow a program that starts with `prefix`,
    /// as in a self-extracting archive. Together with a program view,
    /// the archive remains available as an alternative through
    /// [`Self::open_after_program`].
    fn recognizes_after_program(&self, _prefix: &[u8]) -> bool {
        false
    }

    /// Where an archive this provider opens starts after a program, found
    /// by the same search [`Self::open_after_program`] makes, within
    /// `limits`. Detection calls it to list the archive as an
    /// interpretation with its offset; it reads only headers. A search
    /// that reads more than 1 MiB reports it to `progress` as Detecting.
    fn locate_after_program(
        &self,
        _file: &File,
        _limits: &ArchiveLimits,
        _cancel: &CancellationToken,
        _progress: &OpenProgressSink,
    ) -> Result<ProgramSearch, ArchiveError> {
        Ok(ProgramSearch::default())
    }

    /// The format ID of the variant a file named `name` that starts with
    /// `prefix` holds, for detection reports. `None` leaves it to the
    /// registry: the provider's only variant, or the provider ID when it
    /// has several.
    fn recognized_format(&self, _name: &str, _prefix: &[u8]) -> Option<String> {
        None
    }

    /// Whether a `format` this provider reads keeps its contents in other
    /// files that it names, such as a CUE sheet's track files. An open of
    /// such a file, selected by itself, goes through
    /// [`Self::open_with_sidecars`] even when the provider reads windows.
    fn needs_sidecars(&self, _format: &str) -> bool {
        false
    }

    /// Whether [`Self::open_with_siblings`] finds the other files of a
    /// format that [`Self::needs_sidecars`] in the archive around it.
    fn reads_siblings(&self) -> bool {
        false
    }

    /// Open an archive of several files that is inside another archive,
    /// where its other files are entries too (#1016).
    #[allow(clippy::too_many_arguments)]
    fn open_with_siblings(
        &self,
        _source: std::sync::Arc<dyn super::source::ReadSource>,
        _siblings: &super::source::Siblings<'_>,
        _meter: &super::source::ReadMeter,
        _policy: &FilenamePolicy,
        _limits: &ArchiveLimits,
        _cancel: &CancellationToken,
        _password: Option<&ArchivePassword>,
        _progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        Err(unrecognized())
    }

    /// Whether [`Self::open_window`] reads a part of a file, such as an
    /// archive after a program or a stored entry. The registry gives a
    /// window only to a provider that reads them, and copies the window
    /// into a private file for the others.
    fn reads_windows(&self) -> bool {
        false
    }

    /// Whether every open adds each byte it reads from
    /// [`ProviderSource::file`] to [`ProviderSource::meter`] as it reads it,
    /// whether the open succeeds or fails. A traversal charges such an
    /// attempt what it read; another one is charged what its session
    /// reports, or, when it fails, one pass of its file.
    fn meters_reads(&self) -> bool {
        false
    }

    /// Whether [`Self::open_set`] reads a set of files where they are,
    /// such as a split ZIP's (#491), instead of a private copy of them.
    fn reads_sets(&self) -> bool {
        false
    }

    /// Open the archive `set` holds, a set of files read where they are,
    /// as one run of bytes; `selected` is the file the user selected among
    /// them. Reads are added to `meter`, as [`Self::open_window`] adds
    /// them, and the open reports to `progress`.
    #[allow(clippy::too_many_arguments)]
    fn open_set(
        &self,
        _selected: ProviderSource,
        _set: std::sync::Arc<dyn super::source::ReadSource>,
        _meter: &super::source::ReadMeter,
        _policy: &FilenamePolicy,
        _limits: &ArchiveLimits,
        _cancel: &CancellationToken,
        _password: Option<&ArchivePassword>,
        _progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        Err(ArchiveError::Unsupported(
            "provider does not read a set of files".into(),
        ))
    }

    /// Accept random reads from a logical disk without materializing it.
    fn reads_mapped(&self) -> bool {
        false
    }

    fn open_mapped(
        &self,
        _source: std::sync::Arc<dyn super::source::ReadSource>,
        _meter: &super::source::ReadMeter,
        _names: &FilenamePolicy,
        _limits: &ArchiveLimits,
        _cancel: &CancellationToken,
        _progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        Err(ArchiveError::Unsupported(
            "This provider requires a file.".into(),
        ))
    }

    /// Whether [`Self::open_lent`] reads bytes a native preview host lends
    /// where they are (#94).
    fn reads_lent(&self) -> bool {
        false
    }

    /// Open the archive in `source`, bytes a native preview host lends for
    /// one request and that have no path to open again. Reads are added
    /// to `meter`, and the open reports to `progress`. The archive is read
    /// only: nothing is written back to a lent stream.
    #[allow(clippy::too_many_arguments)]
    fn open_lent(
        &self,
        _source: std::sync::Arc<dyn super::source::ReadSource>,
        _meter: &super::source::ReadMeter,
        _policy: &FilenamePolicy,
        _limits: &ArchiveLimits,
        _cancel: &CancellationToken,
        _password: Option<&ArchivePassword>,
        _progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        Err(ArchiveError::Unsupported(
            "provider does not read a lent stream".into(),
        ))
    }

    /// Open the archive in `window` of `source.file`; offsets inside it
    /// count from `window.start`, and nothing outside it is read. Reads
    /// are added to `meter`, so the traversal budget can charge them, and
    /// the open reports to `progress` as [`Self::open_with_progress`] does.
    #[allow(clippy::too_many_arguments)]
    fn open_window(
        &self,
        _source: ProviderSource,
        _window: super::source::SourceWindow,
        _meter: &super::source::ReadMeter,
        _policy: &FilenamePolicy,
        _limits: &ArchiveLimits,
        _cancel: &CancellationToken,
        _password: Option<&ArchivePassword>,
        _progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        Err(ArchiveError::Unsupported(
            "provider does not read a part of a file".into(),
        ))
    }

    /// For a provider whose document is one compressed stream: the first
    /// bytes the stream in `input` decodes to, at most `limit`, for another
    /// provider to recognize what it holds (a TAR inside gzip). The file is
    /// named `name` and starts with `prefix`; `input` reads it from its
    /// start. `None` when the provider does not decode streams, or the
    /// start does not decode.
    #[allow(clippy::too_many_arguments)]
    fn decoded_prefix(
        &self,
        _name: &str,
        _prefix: &[u8],
        _input: &mut dyn Read,
        _limit: usize,
        _limits: &ArchiveLimits,
        _cancel: &CancellationToken,
    ) -> Result<Option<Vec<u8>>, ArchiveError> {
        Ok(None)
    }

    /// Recognition of what a compressed stream holds, from the first bytes
    /// it decodes to. Detection then offers this provider, which reads the
    /// stream itself, as the file's default interpretation, and the
    /// stream's own provider as the alternative.
    fn recognizes_payload(&self, _name: &str, _decoded: &[u8]) -> bool {
        false
    }

    /// Recognition of what an archive with another provider's signature
    /// holds, from its first members: a Debian package is an `ar` archive,
    /// and a macOS package a XAR. `input` reads the file, which starts with
    /// `prefix`, from its start. The answer says in words what was found.
    /// Detection then offers this provider as the file's default
    /// interpretation, and the archive itself as the alternative.
    fn recognizes_contents(
        &self,
        _prefix: &[u8],
        _input: &mut dyn Read,
        _limits: &ArchiveLimits,
        _cancel: &CancellationToken,
    ) -> Result<Option<&'static str>, ArchiveError> {
        Ok(None)
    }

    /// Open the archive that follows a program, or `None` when none does,
    /// so the file keeps its diagnosis as a program. Once an archive is
    /// found, its own failures are errors, as from [`Self::open`].
    fn open_after_program(
        &self,
        _source: ProviderSource,
        _policy: &FilenamePolicy,
        _limits: &ArchiveLimits,
        _cancel: &CancellationToken,
        _password: Option<&ArchivePassword>,
    ) -> Result<Option<OpenedArchive>, ArchiveError> {
        Ok(None)
    }

    /// [`Self::open_after_program`], reporting how far the open has come to
    /// `progress`. The default opens without reporting.
    fn open_after_program_with_progress(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
        _progress: &OpenProgressSink,
    ) -> Result<Option<OpenedArchive>, ArchiveError> {
        self.open_after_program(source, policy, limits, cancel, password)
    }

    /// Open the archive in the file the user selected, which may need
    /// files beside it, such as the other volumes of a set (#84).
    /// `sidecars` resolves them under the open's policy and budget; it is
    /// `None` for a layer that has no files beside it, such as an entry of
    /// another archive. `placement` says whether the archive follows a
    /// program, as [`Self::open_after_program`] reads it, and where when
    /// detection found it. A provider without multi-file archives keeps the
    /// default, which ignores `sidecars` and searches after a program again.
    #[allow(clippy::too_many_arguments)]
    fn open_with_sidecars(
        &self,
        source: ProviderSource,
        placement: ArchivePlacement,
        _sidecars: Option<&super::source::SidecarAccess>,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<Option<OpenedArchive>, ArchiveError> {
        match placement {
            ArchivePlacement::AfterProgram { .. } => self.open_after_program_with_progress(
                source, policy, limits, cancel, password, progress,
            ),
            ArchivePlacement::Whole => self
                .open_with_progress(source, policy, limits, cancel, password, progress)
                .map(Some),
        }
    }

    /// Open the archive. `password` is the one the user gave for it, if
    /// any: a provider that reads encrypted archives keeps it in its
    /// session for this document; one that does not ignores it. A password
    /// never reaches a provider any other way.
    fn open(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
    ) -> Result<OpenedArchive, ArchiveError>;

    /// [`Self::open`], reporting how far the open has come to `progress`.
    /// The default opens without reporting; a provider whose open can take
    /// long reports from here and checks `cancel` between records.
    fn open_with_progress(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
        _progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        self.open(source, policy, limits, cancel, password)
    }
}

/// What recovery data can do for an open archive: repair it from its
/// recovery record, or rebuild its volume set from recovery volumes.
/// Formats without recovery data have neither.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RecoveryData {
    /// The archive has a recovery record to repair it from.
    pub record: bool,
    /// The archive is a volume of a set, whose missing or damaged volumes
    /// recovery volumes may rebuild.
    pub volume_set: bool,
}

/// What a provider's search after a program found.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProgramSearch {
    /// Bytes the search read.
    pub bytes_read: u64,
    pub archive: ProgramArchive,
}

/// Where the archive a provider opens from a file starts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArchivePlacement {
    /// The file is the archive, read from its start.
    Whole,
    /// The archive follows a program, as in a self-extracting archive.
    /// `start` is where [`ArchiveProvider::locate_after_program`] found it
    /// during detection; without it the provider searches again.
    AfterProgram { start: Option<u64> },
}

/// Whether an archive follows a program, and where.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ProgramArchive {
    /// None follows.
    #[default]
    None,
    /// One starts at this offset.
    At(u64),
    /// A known installer layout in the program's overlay. As with packages
    /// inside XAR, prefer its contents and keep the enclosing file available.
    Contents { format: &'static str, start: u64 },
    /// A file system that the program mounts. It is a choice beside the view
    /// of the program.
    Volume { format: &'static str, start: u64 },
    /// One follows whose headers are encrypted: where it starts shows only
    /// once it is opened with its password.
    Encrypted,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EntryAccess {
    Preview,
    Extract,
}

impl EntryAccess {
    const fn capability(self) -> ArchiveCapability {
        match self {
            Self::Preview => ArchiveCapability::Preview,
            Self::Extract => ArchiveCapability::Extract,
        }
    }
}

/// A provider's source state pinned for this document's lifetime. Checks called
/// by the UI use retained metadata. Reads and writes run in the archive worker.
pub trait ArchiveSession: fmt::Debug + Send + Sync {
    /// Keep `file` in place of the handle the session has, which is closed.
    /// A writer calls this at the end of a save, with the file it published
    /// opened under its new name. While the private folder of the save is
    /// removed, `file` can be an empty one, and nothing reads the session.
    fn hold_file(&mut self, _file: fs::File) -> Result<(), ArchiveError> {
        Err(ArchiveError::Unsupported(
            "this document cannot take another handle to its file".into(),
        ))
    }

    /// Whether `file` is the same open filesystem object the provider kept.
    /// Only a retained file handle can establish this identity.
    fn matches_host_file(&self, _file: &super::source::HostFile) -> bool {
        false
    }

    /// A validated logical disk and its allocated runs. Other file
    /// entries use a direct window or the ordinary streamed copy.
    fn mapped_entry(
        &self,
        _entry: EntryId,
        _parent: &std::sync::Arc<dyn super::source::ReadSource>,
        _identity: &super::source::SourceIdentity,
        _request: &super::source::OpenRequest<'_>,
    ) -> Result<Option<std::sync::Arc<dyn super::source::ReadSource>>, ArchiveError> {
        Ok(None)
    }

    /// Largest transient buffer the provider must hold to decode the
    /// entry into a nested source. The reservation ends with the copy.
    fn copy_workspace(&self, _entry: EntryId) -> Result<u64, ArchiveError> {
        Ok(0)
    }

    /// Retained disk map bytes that are not entry names or comments.
    fn map_bytes(&self) -> u64 {
        0
    }

    /// A strictly smaller, stored region to open directly as a child.
    /// Only return this after validating the layout and source identity.
    /// Entries with a codec or a payload checksum go through the stream.
    fn entry_window(
        &self,
        _entry: EntryId,
    ) -> Result<Option<super::source::SourceWindow>, ArchiveError> {
        Ok(None)
    }

    /// Whether the entry is a disk, a partition, a volume, a snapshot or a
    /// track that the image or its partition table describes, rather than a
    /// file that somebody put into the archive (#1057).
    fn is_disk_part(&self, _entry: EntryId) -> bool {
        false
    }

    /// The bytes of a file entry where they are, when the archive has them
    /// in one piece and as they are. For a look at the contents before a
    /// copy is made: no checksum is compared, so an archive in the entry is
    /// opened by [`Self::entry_window`] or from a copy.
    fn stored_source(
        self: Arc<Self>,
        entry: EntryId,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        identity: super::source::SourceIdentity,
    ) -> Result<Option<Arc<dyn super::source::ReadSource>>, ArchiveError> {
        let range = self.open_positioned(entry, policy, limits, cancel)?;
        Ok(range.map(|range| range.into_source(identity, limits, cancel)))
    }

    /// The length of every file this session reads, when the archive is
    /// more than the file it was opened from, as a volume set is (#84).
    fn source_length(&self) -> Option<u64> {
        None
    }

    /// Every volume of the set this session reads itself, in order, as a
    /// RAR set is. Empty for one file, and for a set the source joins.
    fn volume_files(&self) -> Vec<std::path::PathBuf> {
        Vec::new()
    }

    /// Pinned inputs that may belong to another archive or installation.
    /// Use the identities from the open even if their names move later.
    fn shared_inputs(&self) -> Option<&super::source::Parts> {
        None
    }

    /// The archive and its shared inputs must never move automatically.
    fn has_shared_inputs(&self) -> bool {
        self.shared_inputs()
            .is_some_and(|parts| !parts.files().is_empty())
    }

    /// Retained, format-specific metadata; unknown fields stay absent.
    /// Whether a container-specific header records a nonempty comment
    /// outside the shared archive and entry comment fields.
    fn has_format_header_comment(&self) -> bool {
        false
    }

    fn metadata_properties(&self, _entry: Option<EntryId>) -> super::ProviderMetadataProperties {
        super::ProviderMetadataProperties::default()
    }

    /// [`metadata_properties`](Self::metadata_properties) with the text that
    /// has the encoding of the names read by `policy`.
    fn metadata_properties_by(
        &self,
        entry: Option<EntryId>,
        _policy: &FilenamePolicy,
    ) -> super::ProviderMetadataProperties {
        self.metadata_properties(entry)
    }

    /// What someone who extracts from this archive should know about the whole
    /// of it, such as that its end may be missing. It is no damage. The
    /// warnings of the archive have it too.
    fn cautions(&self) -> Vec<String> {
        Vec::new()
    }

    /// What someone who extracts this entry should know about the file they
    /// get. The review and the report of an extraction give it once.
    fn extraction_note(&self, _entry: EntryId) -> Option<&'static str> {
        None
    }

    /// The messages in `selection` as mail files to write (#1043). Only a
    /// format whose messages are no files themselves has them.
    fn message_files(
        &self,
        _selection: &super::ExtractionSelection,
        _policy: &FilenamePolicy,
        _cancel: &CancellationToken,
    ) -> Result<super::message_export::MessageList, ArchiveError> {
        Err(ArchiveError::Unsupported(
            super::message_export::NO_STORE.into(),
        ))
    }

    /// Whether the archive is one whose messages [`Self::message_files`]
    /// takes.
    fn exports_messages(&self) -> bool {
        false
    }

    /// Whether the entry is a message that [`Self::message_files`] takes, or
    /// a folder with such messages.
    fn has_messages(&self, _entry: EntryId) -> bool {
        false
    }

    /// Revalidate this exact source's metadata without requiring payload access.
    /// A listing-only provider can implement this without an extraction stream.
    fn verify_metadata(
        &self,
        _limits: &ArchiveLimits,
        _cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        Err(ArchiveError::Unsupported(
            "provider cannot revalidate metadata for export".into(),
        ))
    }

    fn check_entry(&self, access: EntryAccess, _id: EntryId) -> Result<(), ArchiveError> {
        Err(unavailable(access.capability()))
    }

    /// Give the session the password for its encrypted entries, for the
    /// rest of this document's life. `entry` is the entry the user wanted
    /// to read when asked, which the provider checks the password against
    /// when its format can. A password the format's check rejects is not
    /// kept and returns `WrongPassword`; one it cannot check is kept and
    /// tried when an entry is read. The session tries only this password,
    /// once per entry; it never guesses.
    fn unlock(
        &self,
        _password: &ArchivePassword,
        _entry: Option<EntryId>,
        _cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        Err(ArchiveError::Unsupported(
            "this archive format takes no password".into(),
        ))
    }

    /// Does successful extraction unlock prove this exact candidate before
    /// any output? A tentative session password does not provide that proof.
    #[cfg(target_os = "macos")]
    fn verifies_extraction_password(&self) -> bool {
        false
    }

    /// Whether the password the session holds, but never proved, opens the
    /// first encrypted data that extracting `entries` reads; `None` stands
    /// for every entry. Only `WrongPassword` and a cancel are errors. What a
    /// short read cannot tell is left to the extraction, and so is any other
    /// problem of the data.
    #[cfg(target_os = "macos")]
    fn check_held_password(
        &self,
        _entries: Option<&[EntryId]>,
        _limits: &StreamLimits,
        _cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        Ok(())
    }

    /// Accept a password before a previously suspended extraction tries to
    /// write again. Providers with no password check value can test it with
    /// a read in isolation before putting it in the document session.
    fn unlock_for_extraction(
        &self,
        password: &ArchivePassword,
        entry: Option<EntryId>,
        _limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        self.unlock(password, entry, cancel)
    }

    /// What the session knows about its password.
    fn password_status(&self) -> PasswordStatus {
        PasswordStatus::NotNeeded
    }

    /// What the open of this document compared, and what reading or testing
    /// an entry compares, in sentences for a report. Empty where the
    /// format's checks need no words of their own.
    fn checks(&self) -> Vec<String> {
        Vec::new()
    }

    /// What recovery data can do for the archive; see [`RecoveryData`].
    fn recovery_data(&self) -> RecoveryData {
        RecoveryData::default()
    }

    /// Return the verified source handle for a delayed repair of an open
    /// document. Only providers with recovery records can do this.
    #[cfg(all(target_os = "macos", not(arcforge_variant = "unpacker-free")))]
    fn reopen_for_repair(&self) -> Result<std::fs::File, ArchiveError> {
        Err(ArchiveError::Unsupported(
            "this archive has no recovery record".into(),
        ))
    }

    /// Whether an entry without a mark of encryption did not decode without
    /// a password, so that the user can be asked for one before it is read
    /// again.
    fn may_need_password(&self, _entry: EntryId) -> bool {
        false
    }

    /// The user was asked for such a password. The next read of the entry
    /// goes on without one if none was given.
    fn password_was_asked(&self) {}

    /// Drop a password that reading an entry has shown to be wrong, so the
    /// next read asks again. A password that opened encrypted headers is
    /// right and stays.
    fn forget_password(&self) {}

    /// The session's password, to open the same file again for Revert or
    /// Reopen without asking.
    fn password_for_reopen(&self) -> Option<ArchivePassword> {
        None
    }

    /// The entries with their names read by `policy`, reporting to
    /// `progress` as the listing does while the archive opens.
    fn reinterpret(
        &self,
        _policy: &FilenamePolicy,
        _cancel: &CancellationToken,
        _progress: &OpenProgressSink,
    ) -> Result<Vec<ArchiveEntry>, ArchiveError> {
        Err(unavailable(ArchiveCapability::ReinterpretNames))
    }

    fn preview(
        &self,
        _entry: EntryId,
        _policy: &FilenamePolicy,
        _limits: &ArchiveLimits,
        _cancel: &CancellationToken,
    ) -> Result<Vec<u8>, ArchiveError> {
        Err(unavailable(ArchiveCapability::Preview))
    }

    /// As [`preview`](Self::preview), reporting to `progress` the entry's
    /// bytes read, as [`OpenPhase::Copying`](super::OpenPhase::Copying) of
    /// its size, and apart from them the bytes decoded only to reach it,
    /// such as the members before it in a solid 7z block or a compressed
    /// TAR. A provider that reads only the entry reports nothing.
    fn preview_with_progress(
        &self,
        entry: EntryId,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _progress: &OpenProgressSink,
    ) -> Result<Vec<u8>, ArchiveError> {
        self.preview(entry, policy, limits, cancel)
    }

    /// Read a preview and report whether the decoded payload was checked.
    /// A provider with optional per-stream checks reports the decode result.
    fn preview_with_integrity(
        &self,
        entry: EntryId,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        progress: &OpenProgressSink,
    ) -> Result<(Vec<u8>, bool), ArchiveError> {
        let bytes = self.preview_with_progress(entry, policy, limits, cancel, progress)?;
        Ok((bytes, self.preview_checks_data()))
    }

    /// A fixed capability for presenting direct-read commands without opening a reader.
    fn supports_positioned_reads(&self) -> bool {
        false
    }

    /// May two consecutive, ordinary files share a bounded decoder pass
    /// for a mounted folder? Only opt in for a known, shared stream.
    fn share_folder_decode(
        &self,
        _first: EntryId,
        _second: EntryId,
        _limits: &StreamLimits,
    ) -> bool {
        false
    }

    /// How much room an entry with holes takes on a volume that keeps them
    /// free. `None` for an entry without holes: every byte takes room.
    fn room_without_holes(&self, _entry: EntryId) -> Option<u64> {
        None
    }

    /// How many bytes this file's decoder has to pass before its data, such
    /// as the earlier files of a solid block. A listing answers this.
    fn decoded_before(&self, _entry: EntryId) -> u64 {
        0
    }

    /// Verify the source once for a group of direct member reads.
    fn start_positioned(
        &self,
        _limits: &ArchiveLimits,
        _cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        Err(ArchiveError::Unsupported(
            "this provider does not offer positioned reads".into(),
        ))
    }

    /// Use the checked listing and revalidate the selected member on open.
    fn open_positioned(
        self: Arc<Self>,
        _entry: EntryId,
        _policy: &FilenamePolicy,
        _limits: &ArchiveLimits,
        _cancel: &CancellationToken,
    ) -> Result<Option<EntryPreviewRange>, ArchiveError> {
        Ok(None)
    }

    /// Whether retained metadata allows a direct range view.
    fn supports_preview_range(&self, _entry: EntryId) -> bool {
        false
    }

    /// Prepare a directly readable entry without decoding or verifying its
    /// whole payload. `None` means this member requires another preview path.
    fn open_preview_range(
        self: Arc<Self>,
        _entry: EntryId,
        _policy: &FilenamePolicy,
        _limits: &ArchiveLimits,
        _cancel: &CancellationToken,
    ) -> Result<Option<EntryPreviewRange>, ArchiveError> {
        Ok(None)
    }

    /// Whether a preview of `entry` keeps to `limits` in the work it does
    /// besides reading the entry: rechecking the archive's metadata, and
    /// decoding the entries a solid entry depends on. The entry's own sizes
    /// are the caller's to compare with the preview size limits.
    fn preview_within(&self, _entry: EntryId, _limits: &ArchiveLimits) -> bool {
        true
    }

    /// How many bytes of the archive file the open read, when the provider
    /// counts them, so a caller can charge them to a read limit it shares
    /// between the open and what follows.
    fn bytes_read_opening(&self) -> Option<u64> {
        None
    }

    /// Whether [`preview`](Self::preview) checks the bytes against a
    /// checksum the archive records. A TAR records none.
    fn preview_checks_data(&self) -> bool {
        true
    }

    /// Validate a protected folder read before exposing any bytes. If
    /// checking this member requires decoding through a later member of
    /// the same stream, return that last member. Only providers with a
    /// complete integrity check can opt in.
    fn protected_folder_tail(&self, _entry: EntryId) -> Result<Option<EntryId>, ArchiveError> {
        Err(ArchiveError::Unsupported("protected folder reads".into()))
    }

    /// A cache fill after the group has verified the listing. Providers
    /// retain their normal stream checks unless they can validate a local
    /// member against the checked listing.
    fn begin_positioned_stream<'a>(
        &'a self,
        reads: &'a super::PositionedReads,
        limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<ArchiveStream<'a>, ArchiveError> {
        self.begin_stream(reads.policy_for(self)?, limits, cancel)
    }

    fn begin_stream<'a>(
        &'a self,
        _policy: &'a FilenamePolicy,
        _limits: &StreamLimits,
        _cancel: &CancellationToken,
    ) -> Result<ArchiveStream<'a>, ArchiveError> {
        Err(unavailable(ArchiveCapability::Extract))
    }

    fn check_rename(&self, _entry: EntryId, _name: &str) -> Result<(), ArchiveError> {
        Err(unavailable(ArchiveCapability::Rename))
    }

    /// What a user should know before the first change of this archive, whose
    /// file is called `name`.
    fn change_warning(&self, _name: &str) -> Option<super::ChangeWarning> {
        None
    }

    /// What a user should know about the files that `edits` add or replace
    /// before a save writes them.
    fn input_warnings(&self, _edits: ArchiveEdits<'_>) -> Vec<String> {
        Vec::new()
    }

    /// Whether a save leaves the files beside the archive that it reads as
    /// they are, so that it writes only the archive.
    fn saves_alone(&self) -> bool {
        false
    }

    /// What a symbolic link leads to once a save has given it `name`, where
    /// the format does not store the target from the folder of the link.
    fn renamed_link(&self, _entry: EntryId, _name: &str) -> Option<String> {
        None
    }

    /// Whether a save renames and copies a symbolic link entry, keeping its
    /// target as it is. Renaming and copying refuse links otherwise.
    fn edits_links(&self) -> bool {
        false
    }

    /// Check that new files and folders may go into `folder`, a path without
    /// its last slash, or the top of the archive when it is empty.
    fn check_new_entries(&self, _folder: &str) -> Result<(), ArchiveError> {
        Ok(())
    }

    /// Check that `entry` may be deleted from an archive whose entries can be.
    fn check_deletion(&self, _entry: EntryId) -> Result<(), ArchiveError> {
        Ok(())
    }

    /// Check that `comment` can be written as this archive's comment.
    fn check_archive_comment(&self, _comment: &str) -> Result<(), ArchiveError> {
        Err(unavailable(ArchiveCapability::EditComment))
    }

    /// The most bytes of UTF-8 a new comment of this archive may have, for
    /// a format whose comment can be edited; [`Self::check_archive_comment`]
    /// refuses a longer one.
    fn archive_comment_limit(&self) -> Option<usize> {
        None
    }

    /// Damage after the last entry the listing holds, which a test of the
    /// whole archive reports: the entries before it were read.
    fn damage(&self) -> Option<String> {
        None
    }

    /// Compare the checksums that the archive has besides those of its
    /// entries, as the MD5 rows of a VPK are (#1023). A test of the whole
    /// archive calls this after the entries, with what is left of its
    /// limits. Gives what does not match, and how many bytes were read;
    /// `read` is told that number on the way.
    fn verify_rest(
        &self,
        _limits: &StreamLimits,
        _cancel: &CancellationToken,
        _read: &mut dyn FnMut(u64),
    ) -> Result<(Option<String>, u64), ArchiveError> {
        Ok((None, 0))
    }

    /// Whether the damage can have changed the data of listed entries without
    /// a check of their own, as a wrong checksum of the stream around a TAR
    /// does: which of them are wrong is not known.
    fn contents_in_doubt(&self) -> bool {
        false
    }

    /// What an extraction says about [`Self::damage`], because the list can
    /// lack entries that the archive has: where it is damaged and why.
    fn extraction_damage(&self) -> Option<String> {
        self.damage().map(|damage| {
            let damage = damage.trim_end_matches('.');
            let doubt = if self.contents_in_doubt() {
                " The contents of extracted files can be wrong."
            } else {
                ""
            };
            format!("The archive is damaged: {damage}.{doubt}")
        })
    }

    /// What the file holds, or held, that the listing does not have, as a
    /// clause: entries past damage or a cut, or data that is no part of the
    /// archive. An extraction of every listed entry is then not all of it.
    fn unlisted_part(&self) -> Option<String> {
        self.damage()
    }

    /// Why extraction leaves out `entry`, which has nothing to create, when
    /// the provider knows more than the entry's kind says.
    fn extraction_skip(&self, _entry: EntryId) -> Option<SkipReason> {
        None
    }

    /// What reading the entries found besides them that the user should know,
    /// as sentences: data behind a compressed stream, which nothing sees
    /// before the stream is decoded. Asked once the reading is done.
    fn found_while_reading(&self) -> Vec<String> {
        Vec::new()
    }

    /// Why `entry` cannot be read, as a clause, such as the numbered file
    /// that a VPK lacks, or a method that ArcForge does not read. An
    /// extraction leaves the entry out, and its report gives the reason with
    /// the first of the entries that have it.
    fn unread_reason(&self, _entry: EntryId) -> Option<Cow<'_, str>> {
        None
    }

    /// The file with the data that some entries of an open archive lack, when the
    /// user can choose it.
    fn missing_source(&self) -> Option<MissingSource> {
        None
    }

    /// The solid stream that holds `entry`'s data, when reading it decodes
    /// the data of other entries stored before it there: a solid 7z block
    /// of more than one file, or a solid RAR. Entries with the same value
    /// share one stream. `None` when the entry is decoded on its own.
    fn solid_group(&self, _entry: EntryId) -> Option<u64> {
        None
    }

    /// What `entry`, named like an AppleDouble file (`._name`), holds
    /// when the provider read it while listing the archive, as a TAR does.
    /// `None` leaves the check to [`super::check_apple_double`], which
    /// reads it through a stream when something needs it.
    fn apple_double_checked(&self, _entry: EntryId) -> Option<super::AppleDoubleContent> {
        None
    }

    /// Whether a later entry with the same path replaces an earlier one, as
    /// in a TAR that `tar -r` appended to: extraction then writes the later
    /// entry and reports the earlier as superseded.
    fn later_entries_replace(&self) -> bool {
        false
    }

    /// The path below the top folder that the link target `target` names when
    /// it starts at the top of a file system, in an archive whose top folder is
    /// that top: a package, or the image of a disk with Linux.
    fn target_from_top<'a>(&self, _target: &'a str) -> Option<&'a str> {
        None
    }

    /// Why this archive turned off `capability`, which its format declares,
    /// when the provider can say more than the support records.
    fn disabled_reason(&self, _capability: ArchiveCapability) -> Option<String> {
        None
    }

    /// Why Direct Mode, which saves after every edit, is not offered for
    /// this archive although it can be saved over its file: each save
    /// costs far more than the change, as in a compressed TAR (#102).
    fn direct_mode_blocker(&self) -> Option<String> {
        None
    }

    /// The limits a save of this archive takes from the ZIP write profile
    /// `profile`: the profile itself for a ZIP. A provider whose saves the
    /// profile does not cover returns [`StreamLimits::user_started`], so its
    /// save, and the review of it, has no limit. Such a save still honors
    /// the limits a caller passes it directly, as the CLI passes the ones a
    /// script sets.
    fn save_limits(&self, profile: &StreamLimits) -> StreamLimits {
        profile.clone()
    }

    /// Check that a copy of `entry` named `name` can be saved: its data can be
    /// copied as it is, and its metadata written under the new name, with the
    /// comment of a staged UTF-8 conversion when there is one.
    fn check_copy(
        &self,
        _entry: EntryId,
        _name: &str,
        _conversion: Option<&super::Utf8Conversion>,
    ) -> Result<(), ArchiveError> {
        Err(unavailable(ArchiveCapability::CopyEntries))
    }

    /// Preview the old metadata that replacing this payload will discard.
    fn preview_replacement_metadata(
        &self,
        _entry: EntryId,
        _edits: ArchiveEdits<'_>,
        _mode: u32,
    ) -> Result<super::ZipReplacementMetadata, ArchiveError> {
        Err(unavailable(ArchiveCapability::AddFiles))
    }

    /// Validate and preview one explicit UTF-8 name/comment representation using
    /// retained source bytes. This does not create output or alter reading policy.
    fn prepare_utf8_entry(
        &self,
        _entry: EntryId,
        _name: &str,
        _choice: CommentChoice,
        _replacing_payload: bool,
    ) -> Result<Utf8EntryMetadata, ArchiveError> {
        Err(unavailable(ArchiveCapability::ConvertFilenames))
    }

    /// Check the metadata of every retained and copied record before offering
    /// to stage a conversion. The writer still validates the source and data.
    fn check_conversion_output(
        &self,
        _edits: ArchiveEdits<'_>,
        _deadline: Option<Instant>,
        _cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        Err(unavailable(ArchiveCapability::ConvertFilenames))
    }

    /// Check the same ZIP metadata and layout the writer will consume, with
    /// no stage or output created.
    fn preview_rewrite(
        &self,
        _policy: &FilenamePolicy,
        _edits: ArchiveEdits<'_>,
        _destination: &Path,
        _publication: Publication,
        _limits: &StreamLimits,
        _cancel: &CancellationToken,
    ) -> Result<RewriteMetadataPreview, ArchiveError> {
        Err(unavailable(ArchiveCapability::SaveCopy))
    }

    /// Verify the proposed archive before publishing it at `destination`.
    /// `NewFile` requires a vacant name. The replacing publications require
    /// `ReplaceArchive` and must never delete the old file to make room.
    /// Successful return is the commit point for the caller, including when
    /// cancellation arrives late. `SaveNotPublished` means neither the source
    /// nor the destination was replaced.
    fn save_copy(
        &self,
        policy: &FilenamePolicy,
        edits: ArchiveEdits<'_>,
        destination: &Path,
        publication: Publication,
        limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<WrittenArchive, ArchiveError> {
        self.save_copy_reviewed(
            policy,
            edits,
            destination,
            publication,
            limits,
            cancel,
            None,
            &WorkProgressSink::default(),
        )
    }

    /// Like `save_copy`, with an optional decision after verifying the stage
    /// and observing any actual metadata losses, before publication. The
    /// save reports to `progress` as it checks the entries it keeps, writes
    /// them and reads the written stage back, with the entries and bytes
    /// done; cancellation is checked between entries throughout.
    #[allow(clippy::too_many_arguments)]
    fn save_copy_reviewed(
        &self,
        _policy: &FilenamePolicy,
        _edits: ArchiveEdits<'_>,
        _destination: &Path,
        _publication: Publication,
        _limits: &StreamLimits,
        _cancel: &CancellationToken,
        _review: Option<&ReviewRewrite<'_>>,
        _progress: &WorkProgressSink,
    ) -> Result<WrittenArchive, ArchiveError> {
        Err(unavailable(ArchiveCapability::SaveCopy))
    }

    /// Save a new child archive and return the SHA-256 of the verified
    /// output, read while its stage is still private.
    #[allow(clippy::too_many_arguments)]
    fn save_sealed_copy(
        &self,
        _policy: &FilenamePolicy,
        _edits: ArchiveEdits<'_>,
        _destination: &Path,
        _limits: &StreamLimits,
        _cancel: &CancellationToken,
        _review: &ReviewRewrite<'_>,
        _progress: &WorkProgressSink,
    ) -> Result<(WrittenArchive, [u8; 32]), ArchiveError> {
        Err(unavailable(ArchiveCapability::SaveCopy))
    }
}

pub(super) fn unavailable(capability: ArchiveCapability) -> ArchiveError {
    ArchiveError::Unsupported(format!("provider does not implement {}", capability.name()))
}

/// Distance between a speculative request and its ordered copy.
pub(crate) const STREAM_LOOKAHEAD: usize = 12;

/// An output that takes the holes of a file without their zeros.
pub trait SparseSink: Write {
    /// The next `length` bytes are zeros that need no room.
    fn hole(&mut self, length: u64) -> std::io::Result<()>;
}

pub trait EntryStream {
    /// Validate the selected entries and their source metadata before the caller
    /// creates a destination. This consumes no payload output and must honor the
    /// stream's read/time limits. An error poisons the stream as for copying.
    /// The borrowed iterator keeps this mandatory provider boundary object-safe
    /// without allocating a second selection list.
    fn preflight_entries(
        &mut self,
        entries: &mut dyn Iterator<Item = EntryId>,
    ) -> Result<(), ArchiveError>;

    /// Optionally start decoding a soon-to-be-written file. This is only
    /// a hint after preflight. It must not change verification, ordering,
    /// or output limits. A failed or canceled stream must ignore the hint.
    /// Charge any extra reads to the same operation as the ordered copy.
    fn prepare_entry(&mut self, _entry: EntryId) {}

    /// Write a complete verified entry to the caller's sink. An error poisons
    /// the stream. The caller owns placement, flushing and partial reports.
    fn copy_entry(
        &mut self,
        entry: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError>;

    /// Read an entry to its end into `sink` to check it, as `copy_entry`
    /// does, and also a symbolic link, whose target is its data. Extraction
    /// calls this only to read a link's target into memory and check it, so
    /// a link is never written out as a file.
    fn verify_entry(
        &mut self,
        entry: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        self.copy_entry(entry, sink, progress)
    }

    /// [`Self::copy_entry`] for an output that can have holes. A format that
    /// does not know of holes writes every byte.
    fn copy_sparse_entry(
        &mut self,
        entry: EntryId,
        sink: &mut dyn SparseSink,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        self.copy_entry(entry, sink, progress)
    }

    /// The entries the caller will read, in this order, with `copy_entry`
    /// or `verify_entry`, without announcing them to `preflight_entries`:
    /// Test and Hash, which report an entry that cannot be read and go on.
    /// Nothing is checked or read here. A stream whose decoders need more
    /// memory for later entries then refuses an entry with the most that
    /// it and the ones after it need, so agreeing to that amount once lets
    /// the whole read finish. A stream that does not use it ignores it.
    fn will_read(&mut self, _entries: &mut dyn Iterator<Item = EntryId>) {}

    /// The archive was opened for this work, so what the open checked counts:
    /// `verify_entry` need not read data again that the open decoded to its end
    /// and compared. Not for a test of a document that has been open for some
    /// time, which is to say what the disk has now.
    fn count_the_open(&mut self) {}

    /// After `copy_entry` or `verify_entry` failed on the entry's own data
    /// (a size or CRC mismatch, data that does not decode, or a method or
    /// kind the stream does not read), let the stream go on with other
    /// entries and return true. Return false, and stay poisoned, after a
    /// limit, a cancellation, a change to the source, or a failed read or
    /// write. A test uses this to report every damaged entry without a new
    /// stream for each, whose source check reads the whole directory again.
    /// `finish` still checks the source before any success is reported.
    fn resume_after_entry_error(&mut self) -> bool {
        false
    }

    /// Whether the last entry was read to the end of a solid block in which
    /// data before it is damaged. It has a checksum of its own, but its
    /// success does not confirm an earlier entry that has none.
    fn block_is_damaged(&self) -> bool {
        false
    }

    fn totals(&self) -> StreamTotals;

    /// The source's "downloaded from the internet" mark, read from the open
    /// source, for the caller to set on everything it creates. `None` when
    /// the source has no mark or the system has no such mark.
    fn download_mark(&self) -> Result<Option<DownloadMark>, ArchiveError>;

    /// Revalidate the source before reporting operation success.
    fn finish(self: Box<Self>) -> Result<StreamTotals, ArchiveError>;
}

pub type ArchiveStream<'a> = Box<dyn EntryStream + 'a>;

pub(in crate::archive) struct RegisteredProvider {
    pub(in crate::archive) descriptor: ProviderDescriptor,
    pub(in crate::archive) adapter: Box<dyn ArchiveProvider>,
}

impl RegisteredProvider {
    /// The format ID and label of what a file named `name` that starts
    /// with `prefix` holds, for detection.
    pub(in crate::archive) fn format_of(&self, name: &str, prefix: &[u8]) -> (String, String) {
        let variants = &self.descriptor.variants;
        let id =
            self.adapter
                .recognized_format(name, prefix)
                .or_else(|| match variants.as_slice() {
                    [only] => Some(only.id.clone()),
                    _ => None,
                });
        match id {
            Some(id) => self.named(id),
            None => (self.descriptor.id.clone(), self.descriptor.id.clone()),
        }
    }
    pub(in crate::archive) fn named(&self, id: String) -> (String, String) {
        let label = self
            .descriptor
            .variants
            .iter()
            .find(|variant| variant.id == id)
            .map_or_else(|| id.to_uppercase(), |variant| variant.label.clone());
        (id, label)
    }
}

#[derive(Default)]
pub struct ProviderRegistry {
    providers: Vec<RegisteredProvider>,
}

impl ProviderRegistry {
    /// Create a configurable registry containing the compiled adapters.
    pub fn with_builtins() -> Self {
        let mut registry = Self::default();
        registry
            .register(super::provider::ZipProvider)
            .expect("valid built-in ZIP descriptor");
        registry
            .register(super::stream::StreamProvider::default())
            .expect("valid built-in stream descriptor");
        #[cfg(not(arcforge_variant = "unpacker-free"))]
        {
            registry
                .register(super::rar::RarProvider)
                .expect("valid built-in RAR descriptor");
            registry
                .register(super::sevenz::SevenZipProvider)
                .expect("valid built-in 7z descriptor");
        }
        registry
            .register(super::tar::TarProvider)
            .expect("the built-in TAR descriptor is valid");
        #[cfg(not(arcforge_variant = "unpacker-free"))]
        {
            registry
                .register(super::package::PackageProvider::CONTAINERS)
                .expect("the built-in AR, CPIO and XAR descriptor is valid");
            registry
                .register(super::package::PackageProvider::PACKAGES)
                .expect("the built-in package descriptor is valid");
            registry
                .register(super::cab::CabProvider)
                .expect("the built-in cabinet descriptor is valid");
            registry
                .register(super::wim::WimProvider)
                .expect("the built-in Windows image descriptor is valid");
            registry
                .register(super::compound::CompoundProvider)
                .expect("the compound storage descriptor is valid");
            registry
                .register(super::views::ObjectProvider::Automatic)
                .expect("the object view descriptor is valid");
            registry
                .register(super::views::mail::MailProvider)
                .expect("the mail descriptor is valid");
            registry
                .register(super::views::mac::MacFileProvider)
                .expect("the descriptor of the Mac envelopes is valid");
            registry
                .register(super::views::mac::stuffit::StuffItProvider)
                .expect("the StuffIt descriptor is valid");
            registry
                .register(super::views::disk::DiskProvider::TABLE)
                .expect("the disk image descriptor is valid");
            registry
                .register(super::lha::LhaProvider)
                .expect("the LHA descriptor is valid");
            registry
                .register(super::arj::ArjProvider)
                .expect("the ARJ descriptor is valid");
            registry
                .register(super::chm::ChmProvider)
                .expect("the CHM descriptor is valid");
            registry
                .register(super::installshield::InstallShieldProvider)
                .expect("the InstallShield descriptor is valid");
            registry
                .register(super::installers::InstallerProvider)
                .expect("the installer descriptor is valid");
            registry
                .register(super::games::GameProvider)
                .expect("the game archive descriptor is valid");
            registry
                .register(super::engines::EngineProvider)
                .expect("the game engine descriptor is valid");
            registry
                .register(super::asar::AsarProvider)
                .expect("the ASAR descriptor is valid");
            registry
                .register(super::outlook::OutlookProvider)
                .expect("the Outlook descriptor is valid");
            registry
                .register(super::arc::ArcProvider)
                .expect("the ARC descriptor is valid");
            registry
                .register(super::ace::AceProvider)
                .expect("the ACE descriptor is valid");
        }
        registry
    }

    pub fn register(
        &mut self,
        adapter: impl ArchiveProvider + 'static,
    ) -> Result<(), ArchiveError> {
        let mut descriptor = adapter.descriptor();
        for variant in &mut descriptor.variants {
            variant.keep_compiled();
        }
        if self
            .providers
            .iter()
            .any(|item| item.descriptor.id == descriptor.id)
        {
            return Err(ArchiveError::Unsupported(format!(
                "provider {} is already registered",
                descriptor.id
            )));
        }
        let mut variants = BTreeSet::new();
        if descriptor
            .variants
            .iter()
            .any(|variant| !variants.insert(&variant.id))
        {
            return Err(ArchiveError::Unsupported(format!(
                "provider {} has duplicate format IDs",
                descriptor.id
            )));
        }
        self.providers.push(RegisteredProvider {
            descriptor,
            adapter: Box::new(adapter),
        });
        Ok(())
    }

    pub fn descriptors(&self) -> impl Iterator<Item = &ProviderDescriptor> {
        self.providers.iter().map(|item| &item.descriptor)
    }

    pub(in crate::archive) fn providers(&self) -> impl Iterator<Item = &RegisteredProvider> {
        self.providers.iter()
    }

    pub(in crate::archive) fn provider(&self, id: &str) -> Option<&RegisteredProvider> {
        self.providers.iter().find(|item| item.descriptor.id == id)
    }

    /// Every valid interpretation of the file at `path`, read under
    /// `budget`; see [`super::source::detect`]. Nothing is opened.
    pub fn detect(
        &self,
        path: &Path,
        budget: &super::source::TraversalBudget,
        limits: &ArchiveLimits,
    ) -> Result<super::source::Detection, ArchiveError> {
        let host = super::source::HostFile::open_selected(path)?;
        let name = host
            .path()
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let source: Arc<dyn super::source::ReadSource> = Arc::new(host);
        super::source::detect(self, &source, &name, budget, limits)
    }

    /// Every valid interpretation of the file `entry` of `parent`, read
    /// where it is in the archive; see [`super::source::detect_entry`].
    /// `None` when the entry has to be decoded first.
    pub fn detect_entry(
        &self,
        parent: &ArchiveSnapshot,
        entry: EntryId,
        budget: &super::source::TraversalBudget,
        limits: &ArchiveLimits,
    ) -> Result<Option<super::source::Detection>, ArchiveError> {
        super::source::detect_entry(self, parent, entry, budget, limits)
    }

    /// Open the file at `path` as `request` says: the interpretation it
    /// names, or the default one, under its traversal budget.
    pub fn open_request(
        &self,
        path: &Path,
        request: &super::source::OpenRequest<'_>,
    ) -> Result<ArchiveSnapshot, ArchiveError> {
        super::source::open_host(self, path, request)
    }

    /// Open entry `entry` of `parent` as an archive; see
    /// [`super::source::open_nested`].
    pub fn open_nested(
        &self,
        parent: &ArchiveSnapshot,
        entry: EntryId,
        request: &super::source::OpenRequest<'_>,
    ) -> Result<ArchiveSnapshot, ArchiveError> {
        super::source::open_nested(self, parent, entry, request)
    }

    /// [`Self::open_nested`], saying why a copy that was made did not open,
    /// from its content; see [`super::source::open_nested_diagnosed`].
    pub fn open_nested_diagnosed(
        &self,
        parent: &ArchiveSnapshot,
        entry: EntryId,
        request: &super::source::OpenRequest<'_>,
    ) -> Result<ArchiveSnapshot, Box<super::source::NestedOpenFailure>> {
        super::source::open_nested_diagnosed(self, parent, entry, request)
    }

    pub fn open(
        &self,
        path: &Path,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<ArchiveSnapshot, ArchiveError> {
        self.open_with_progress(
            path,
            policy,
            limits,
            cancel,
            None,
            &OpenProgressSink::default(),
        )
    }

    /// Open `path` with the password the user gave for it. The snapshot's
    /// session keeps the password for this document; nothing else does.
    pub fn open_with_password(
        &self,
        path: &Path,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
    ) -> Result<ArchiveSnapshot, ArchiveError> {
        self.open_with_progress(
            path,
            policy,
            limits,
            cancel,
            password,
            &OpenProgressSink::default(),
        )
    }

    /// [`Self::open_with_password`], reporting how far the open has come to
    /// `progress`.
    pub fn open_with_progress(
        &self,
        path: &Path,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<ArchiveSnapshot, ArchiveError> {
        let level = Level::Ultimate;
        self.open_at_level(level, path, policy, limits, cancel, password, progress)
    }

    /// [`Self::open_with_progress`] for an app whose user has `level` (#1161). A
    /// file above it is refused with [`ArchiveError::NeedsLevel`].
    #[expect(clippy::too_many_arguments, reason = "an open, and what the user has")]
    pub fn open_at_level(
        &self,
        level: Level,
        path: &Path,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<ArchiveSnapshot, ArchiveError> {
        cancel.check()?;
        // One open is a traversal of its own: detection and the provider
        // share the caller's read, metadata and time limits.
        let budget = super::source::TraversalBudget::new(
            super::source::TraversalLimits {
                max_depth: 0,
                max_read_bytes: limits.max_read_bytes,
                max_metadata_bytes: limits.max_metadata_bytes,
                time_limit: limits.operation_timeout,
                ..super::source::TraversalLimits::default()
            },
            cancel,
        );
        let mut request = super::source::OpenRequest::new(policy, limits, &budget);
        request.password = password;
        request.progress = progress.clone();
        request.default_limits = true;
        request.level = level;
        super::source::open_host(self, path, &request)
    }

    /// Open an archive in several files that ArcForge just wrote, from `path`,
    /// the file that opens it. The files are read where they are: a private
    /// copy would need as much space as they take.
    pub(in crate::archive) fn open_written_set(
        &self,
        path: &Path,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<ArchiveSnapshot, ArchiveError> {
        cancel.check()?;
        let policy = FilenamePolicy::default();
        let limits = ArchiveLimits::user_started();
        // The Mac opens the newly published .zip in place. A split ZIP
        // still needs its central directory rewritten with joined offsets.
        // Give that metadata the same private storage as a normal open.
        #[cfg(target_os = "macos")]
        let max_temp_bytes =
            if super::source::split_zip::SetName::parse(path).is_some_and(|set| !set.numbered()) {
                super::source::TraversalLimits::default().max_temp_bytes
            } else {
                0
            };
        #[cfg(not(target_os = "macos"))]
        let max_temp_bytes = 0;
        let budget = super::source::TraversalBudget::new(
            super::source::TraversalLimits {
                max_depth: 0,
                max_read_bytes: limits.max_read_bytes,
                max_metadata_bytes: limits.max_metadata_bytes,
                max_temp_bytes,
                time_limit: limits.operation_timeout,
                ..super::source::TraversalLimits::default()
            },
            cancel,
        );
        let mut request = super::source::OpenRequest::new(&policy, &limits, &budget);
        request.password = password;
        request.progress = progress.clone();
        request.default_limits = true;
        request.in_place = true;
        // No provider may use the directory allowance to copy the payload.
        #[cfg(target_os = "macos")]
        {
            request.spool_limit = Some(0);
        }
        super::source::open_host(self, path, &request)
    }

    /// Open the archive in bytes a native preview host lends for one
    /// request (#94), such as the `IStream` Explorer hands a preview
    /// handler. Detection and the provider read the stream in place under
    /// `limits` where the provider can (ZIP). For a format whose provider
    /// reads only files, a stream of at most `copy_limit` bytes is copied
    /// into a private file first, under a budget of its own, and removed
    /// with the snapshot; a larger one is refused at that limit, and
    /// `copy_limit` 0 refuses every copy as unsupported. The snapshot lists
    /// the archive only, and checks the host's stamp before each operation.
    pub fn open_lent(
        &self,
        source: Arc<super::source::HostStream>,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        copy_limit: u64,
        cancel: &CancellationToken,
    ) -> Result<ArchiveSnapshot, ArchiveError> {
        cancel.check()?;
        policy.validate().map_err(ArchiveError::Unsupported)?;
        let budget = preview_budget(limits, cancel);
        let mut request = super::source::OpenRequest::new(policy, limits, &budget);
        request.lent_copy = copy_limit;
        let name = source.name().to_owned();
        let snapshot =
            super::source::open_detected(self, source, &name, Path::new(&name), None, &request)?;
        let read = budget.usage().read_bytes;
        Ok(snapshot.with_opened_read(read))
    }

    /// Open `path` for a native preview (#94): under `limits`, the short
    /// budget of background work, with no private copy. Joining a split's
    /// parts or copying an archive for a provider that reads only files is
    /// refused at its limit; the files of a split ZIP are read where they
    /// are, as for any open. A file above `level` is refused.
    pub fn open_for_preview(
        &self,
        level: Level,
        path: &Path,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<ArchiveSnapshot, ArchiveError> {
        cancel.check()?;
        let budget = preview_budget(limits, cancel);
        let mut request = super::source::OpenRequest::new(policy, limits, &budget);
        request.spool_limit = Some(0);
        request.level = level;
        super::source::open_host(self, path, &request)
    }

    /// Whether the app would refuse the file at `path` for a user with `level`
    /// (#1161). Only what recognizes the file is read, within the budget of a
    /// preview, and a file that cannot be recognized is not above any level.
    pub fn is_above_level(&self, level: Level, path: &Path, cancel: &CancellationToken) -> bool {
        level != Level::Ultimate
            && super::source::check_level(
                self,
                path,
                level,
                &preview_budget(&ArchiveLimits::default(), cancel),
            )
            .is_err_and(|error| matches!(error, ArchiveError::NeedsLevel { .. }))
    }
}

/// The traversal budget of a preview's open: the caller's read, metadata
/// and time limits, and no temporary disk, so nothing is copied.
fn preview_budget(
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
) -> super::source::TraversalBudget {
    super::source::TraversalBudget::new(
        super::source::TraversalLimits {
            max_depth: 0,
            max_read_bytes: limits.max_read_bytes,
            max_metadata_bytes: limits.max_metadata_bytes,
            max_temp_bytes: 0,
            time_limit: limits.operation_timeout,
            ..super::source::TraversalLimits::default()
        },
        cancel,
    )
}

pub(in crate::archive) fn unrecognized() -> ArchiveError {
    ArchiveError::Unsupported("no registered provider recognized this archive".into())
}

pub fn builtin_registry() -> &'static ProviderRegistry {
    static REGISTRY: OnceLock<ProviderRegistry> = OnceLock::new();
    REGISTRY.get_or_init(ProviderRegistry::with_builtins)
}

pub fn open_archive(
    path: &Path,
    policy: &FilenamePolicy,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
) -> Result<ArchiveSnapshot, ArchiveError> {
    builtin_registry().open(path, policy, limits, cancel)
}

/// Open the archive in a stream a native preview host lends, as
/// [`ProviderRegistry::open_lent`] does.
pub fn open_lent_archive(
    source: Arc<super::source::HostStream>,
    policy: &FilenamePolicy,
    limits: &ArchiveLimits,
    copy_limit: u64,
    cancel: &CancellationToken,
) -> Result<ArchiveSnapshot, ArchiveError> {
    builtin_registry().open_lent(source, policy, limits, copy_limit, cancel)
}

/// Open `path` for a native preview, as [`ProviderRegistry::open_for_preview`]
/// does.
pub fn open_archive_for_preview(
    path: &Path,
    policy: &FilenamePolicy,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
) -> Result<ArchiveSnapshot, ArchiveError> {
    builtin_registry().open_for_preview(Level::Ultimate, path, policy, limits, cancel)
}

/// Open `path` with the password the user gave for it, reporting how far the
/// open has come to `progress`, as [`ProviderRegistry::open_with_progress`]
/// does.
pub fn open_archive_with_progress(
    path: &Path,
    policy: &FilenamePolicy,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    password: Option<&ArchivePassword>,
    progress: &OpenProgressSink,
) -> Result<ArchiveSnapshot, ArchiveError> {
    builtin_registry().open_with_progress(path, policy, limits, cancel, password, progress)
}

/// Open `path` with the password the user gave for it, as
/// [`ProviderRegistry::open_with_password`] does.
pub fn open_archive_with_password(
    path: &Path,
    policy: &FilenamePolicy,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    password: Option<&ArchivePassword>,
) -> Result<ArchiveSnapshot, ArchiveError> {
    builtin_registry().open_with_password(path, policy, limits, cancel, password)
}

pub(in crate::archive) fn snapshot_id() -> Result<String, ArchiveError> {
    let sequence = SNAPSHOT_SEQUENCE
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
            value.checked_add(1)
        })
        .map_err(|_| ArchiveError::LimitExceeded("snapshot identifier space exhausted".into()))?;
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    Ok(format!(
        "{:x}-{timestamp:x}-{sequence:x}",
        std::process::id()
    ))
}

pub(in crate::archive) fn validate_entry_ids(entries: &[ArchiveEntry]) -> Result<(), ArchiveError> {
    if entries
        .iter()
        .enumerate()
        .any(|(index, entry)| entry.id != index as EntryId)
    {
        return Err(ArchiveError::InvalidArchive(
            "provider returned unstable entry IDs".into(),
        ));
    }
    Ok(())
}

/// Refuse an archive with an encrypted entry where this build opens none
/// with a password. It decrypts nothing, so a list of entries that cannot
/// be read would only look like a promise.
pub(in crate::archive) fn refuse_encrypted(entries: &[ArchiveEntry]) -> Result<(), ArchiveError> {
    if !BuildVariant::CURRENT.has(EditionFeature::Passwords)
        && entries.iter().any(|entry| entry.encrypted)
    {
        return Err(ArchiveError::UnsupportedLayout(
            super::UnsupportedLayout::EncryptedZip,
        ));
    }
    Ok(())
}

pub fn reinterpret(
    snapshot: &ArchiveSnapshot,
    policy: &FilenamePolicy,
    cancel: &CancellationToken,
) -> Result<ArchiveSnapshot, ArchiveError> {
    reinterpret_with_progress(snapshot, policy, cancel, &OpenProgressSink::default())
}

/// As [`reinterpret`], reporting the names read as
/// [`OpenPhase::Listing`](super::OpenPhase::Listing).
pub fn reinterpret_with_progress(
    snapshot: &ArchiveSnapshot,
    policy: &FilenamePolicy,
    cancel: &CancellationToken,
    progress: &OpenProgressSink,
) -> Result<ArchiveSnapshot, ArchiveError> {
    cancel.check()?;
    snapshot.require(ArchiveCapability::ReinterpretNames)?;
    snapshot.check_backing()?;
    let entries = snapshot.session.reinterpret(policy, cancel, progress)?;
    validate_entry_ids(&entries)?;
    if entries.len() != snapshot.entries.len() {
        return Err(ArchiveError::InvalidArchive(
            "provider changed the entry count during filename interpretation".into(),
        ));
    }
    Ok(ArchiveSnapshot::from_parts(
        snapshot.id.clone(),
        snapshot.path.clone(),
        snapshot.metadata_revision.clone(),
        ArchiveContents {
            entries,
            compressed_size: snapshot.compressed_size,
            uncompressed_size: snapshot.uncompressed_size,
            comment_hex: snapshot.comment_hex.clone(),
            warnings: snapshot.warnings.clone(),
        },
        policy.clone(),
        snapshot.capabilities.clone(),
        Arc::clone(&snapshot.session),
    )
    .with_origin_of(snapshot))
}

pub fn preview_entry(
    snapshot: &ArchiveSnapshot,
    entry: EntryId,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
) -> Result<EntryPreview, ArchiveError> {
    cancel.check()?;
    snapshot.check_entry(EntryAccess::Preview, entry)?;
    snapshot.check_backing()?;
    let (bytes, verified) = (snapshot.session)
        .preview_with_integrity(
            entry,
            &snapshot.policy,
            limits,
            cancel,
            &OpenProgressSink::default(),
        )
        .map_err(|error| snapshot.or_changed(error))?;
    let text = std::str::from_utf8(&bytes).ok().map(str::to_owned);
    let mut data_hex = String::new();
    for chunk in bytes.chunks(4096) {
        cancel.check()?;
        for byte in chunk {
            write!(data_hex, "{byte:02x}").expect("writing to a String");
        }
    }
    cancel.check()?;
    Ok(EntryPreview {
        entry_id: entry,
        bytes,
        data_hex,
        text,
        crc32_verified: verified,
    })
}

/// Read and verify the same payload as `preview_entry` without formatting
/// a full second representation. The desktop formats its visible rows lazily.
pub fn preview_entry_payload(
    snapshot: &ArchiveSnapshot,
    entry: EntryId,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
) -> Result<EntryPreviewPayload, ArchiveError> {
    preview_entry_payload_with_progress(
        snapshot,
        entry,
        limits,
        cancel,
        &OpenProgressSink::default(),
    )
}

/// As [`preview_entry_payload`], reporting to `progress` how far the read
/// has come, and the bytes decoded only to reach the entry apart from its
/// own: see [`ArchiveSession::preview_with_progress`].
pub fn preview_entry_payload_with_progress(
    snapshot: &ArchiveSnapshot,
    entry: EntryId,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    progress: &OpenProgressSink,
) -> Result<EntryPreviewPayload, ArchiveError> {
    cancel.check()?;
    snapshot.check_entry(EntryAccess::Preview, entry)?;
    snapshot.check_backing()?;
    let (bytes, verified) = (snapshot.session)
        .preview_with_integrity(entry, &snapshot.policy, limits, cancel, progress)
        .map_err(|error| snapshot.or_changed(error))?;
    Ok(EntryPreviewPayload {
        entry_id: entry,
        bytes: Arc::new(bytes),
        crc32_verified: verified,
    })
}

/// Open a range view of a selected entry. The format's direct-read
/// adapter checks archive metadata, and the view keeps the backing source
/// alive for subsequent window requests. The payload's checksum is unread.
pub fn open_entry_preview_range(
    snapshot: &ArchiveSnapshot,
    entry: EntryId,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
) -> Result<Option<EntryPreviewRange>, ArchiveError> {
    cancel.check()?;
    snapshot.check_entry(EntryAccess::Preview, entry)?;
    snapshot.check_backing()?;
    let range = Arc::clone(&snapshot.session)
        .open_preview_range(entry, &snapshot.policy, limits, cancel)
        .map_err(|error| snapshot.or_changed(error))?;
    snapshot.check_backing()?;
    cancel.check()?;
    Ok(range.map(|range| range.with_origin(snapshot.origin.clone())))
}

pub fn begin_stream<'a>(
    snapshot: &'a ArchiveSnapshot,
    limits: &StreamLimits,
    cancel: &CancellationToken,
) -> Result<ArchiveStream<'a>, ArchiveError> {
    cancel.check()?;
    snapshot.require(ArchiveCapability::Extract)?;
    snapshot.check_backing()?;
    snapshot
        .session
        .begin_stream(&snapshot.policy, limits, cancel)
}

/// Where a verified edited archive is published.
#[derive(Clone, Copy, Debug)]
pub enum SaveTarget<'a> {
    /// Save As to a filename that must not exist yet.
    NewFile(&'a Path),
    /// Save over the archive this snapshot was opened from.
    ReplaceSource,
    /// Save As over an existing file the user explicitly chose to replace.
    ReplaceExisting(&'a Path),
}

pub fn save_archive_copy(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    destination: &Path,
    limits: &StreamLimits,
    cancel: &CancellationToken,
) -> Result<SavedArchive, ArchiveError> {
    save_archive(
        snapshot,
        edits,
        SaveTarget::NewFile(destination),
        limits,
        cancel,
    )
}

/// Write, verify and publish staged edits through the provider transaction.
/// A returned error before publication leaves the source and any existing
/// destination unchanged; see `ArchiveSession::save_copy`.
pub fn save_archive(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    target: SaveTarget<'_>,
    limits: &StreamLimits,
    cancel: &CancellationToken,
) -> Result<SavedArchive, ArchiveError> {
    save_archive_with_progress(
        snapshot,
        edits,
        target,
        limits,
        cancel,
        &WorkProgressSink::default(),
    )
}

/// [`save_archive`], reporting how far the save has come to `progress`:
/// the entries it has checked, written and read back, and the bytes.
pub fn save_archive_with_progress(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    target: SaveTarget<'_>,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &WorkProgressSink,
) -> Result<SavedArchive, ArchiveError> {
    save_archive_impl(snapshot, edits, target, limits, cancel, None, progress)
}

/// Check a rewrite and report its metadata effects without writing a stage.
pub fn preview_archive_rewrite(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    target: SaveTarget<'_>,
    limits: &StreamLimits,
    cancel: &CancellationToken,
) -> Result<RewriteMetadataPreview, ArchiveError> {
    super::capabilities::require_editing()?;
    let (destination, publication) = prepare_archive_save(snapshot, edits, target, cancel)?;
    let policy = &snapshot.policy;
    (snapshot.session)
        .preview_rewrite(policy, edits, &destination, publication, limits, cancel)
        .map_err(|error| snapshot.or_changed(error))
}

/// Prepare a private verified output and ask for a decision before publishing.
/// The decision applies to this stage and its verified source and destination.
pub fn save_archive_reviewed(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    target: SaveTarget<'_>,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    review: &ReviewRewrite<'_>,
) -> Result<SavedArchive, ArchiveError> {
    save_archive_reviewed_with_progress(
        snapshot,
        edits,
        target,
        limits,
        cancel,
        review,
        &WorkProgressSink::default(),
    )
}

/// [`save_archive_reviewed`], reporting how far the save has come to
/// `progress`, as [`save_archive_with_progress`] does.
pub fn save_archive_reviewed_with_progress(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    target: SaveTarget<'_>,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    review: &ReviewRewrite<'_>,
    progress: &WorkProgressSink,
) -> Result<SavedArchive, ArchiveError> {
    save_archive_impl(
        snapshot,
        edits,
        target,
        limits,
        cancel,
        Some(review),
        progress,
    )
}

pub(super) fn save_archive_sealed(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    destination: &Path,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    review: &ReviewRewrite<'_>,
    progress: &WorkProgressSink,
) -> Result<(SavedArchive, [u8; 32]), ArchiveError> {
    super::capabilities::require_editing()?;
    let (destination, _) =
        prepare_archive_save(snapshot, edits, SaveTarget::NewFile(destination), cancel)?;
    let id = snapshot_id()?;
    let (written, sha256) = snapshot.session.save_sealed_copy(
        &snapshot.policy,
        edits,
        &destination,
        limits,
        cancel,
        review,
        progress,
    )?;
    Ok((finish_archive_save(id, destination, written, edits), sha256))
}

/// Publish only after the verified stage matches a previous CLI rewrite
/// review, reporting how far the save has come to `progress`.
pub fn save_archive_with_review_id(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    target: SaveTarget<'_>,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    review_id: &str,
    progress: &WorkProgressSink,
) -> Result<SavedArchive, ArchiveError> {
    if edits.is_empty() {
        return Err(ArchiveError::RewriteReviewChanged {
            stage_warnings: Vec::new(),
        });
    }
    let review = |stage: &RewriteMetadataPreview| {
        let approved = stage.approve(review_id)?;
        for input in edits
            .files
            .added
            .values()
            .chain(edits.files.replaced.values())
        {
            cancel.check()?;
            if !input.directory {
                input.verify_explicit_rewrite()?;
            }
        }
        Ok(approved)
    };
    save_archive_reviewed_with_progress(snapshot, edits, target, limits, cancel, &review, progress)
}

fn save_archive_impl(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    target: SaveTarget<'_>,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    review: Option<&ReviewRewrite<'_>>,
    progress: &WorkProgressSink,
) -> Result<SavedArchive, ArchiveError> {
    super::capabilities::require_editing()?;
    let (destination, publication) = prepare_archive_save(snapshot, edits, target, cancel)?;
    let id = snapshot_id()?;
    let written = (snapshot.session)
        .save_copy_reviewed(
            &snapshot.policy,
            edits,
            &destination,
            publication,
            limits,
            cancel,
            review,
            progress,
        )
        .map_err(|error| match error {
            // It can be about the new file, which can be in the place of the source.
            ArchiveError::Io(_) => error,
            error => snapshot.or_changed(error),
        })?;
    Ok(finish_archive_save(id, destination, written, edits))
}

fn finish_archive_save(
    id: String,
    destination: PathBuf,
    mut saved: WrittenArchive,
    edits: ArchiveEdits<'_>,
) -> SavedArchive {
    let snapshot = ArchiveSnapshot::from_parts(
        id,
        destination,
        saved.metadata_revision,
        saved.contents,
        saved.policy,
        saved.capabilities,
        saved.session,
    );
    if !super::StagedInput::acknowledge_recovered_editor_saves(
        edits.files.replaced.values(),
        &snapshot,
    ) {
        saved.report.post_commit_warnings.push(
            "ArcForge saved the edit but could not update its recovery record. The editor’s copy is kept.".into(),
        );
    }
    SavedArchive {
        report: saved.report,
        snapshot,
    }
}

fn prepare_archive_save(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    target: SaveTarget<'_>,
    cancel: &CancellationToken,
) -> Result<(PathBuf, Publication), ArchiveError> {
    cancel.check()?;
    snapshot.require(ArchiveCapability::SaveCopy)?;
    let (destination, publication) = match target {
        SaveTarget::NewFile(path) => (path, Publication::NewFile),
        SaveTarget::ReplaceSource => (snapshot.path(), Publication::ReplaceSource),
        SaveTarget::ReplaceExisting(path) => (path, Publication::ReplaceExisting),
    };
    if publication != Publication::NewFile {
        snapshot.require(ArchiveCapability::ReplaceArchive)?;
    }
    if !edits.removed.is_empty() {
        snapshot.require(ArchiveCapability::Delete)?;
    }
    if !edits.renamed.is_empty() {
        snapshot.require(ArchiveCapability::Rename)?;
    }
    if !edits.utf8.is_empty() {
        snapshot.require(ArchiveCapability::ConvertFilenames)?;
    }
    if let Some(comment) = edits.archive_comment {
        super::editing::validate_archive_comment(snapshot, comment)?;
    }
    if !edits.new_folders.is_empty() {
        snapshot.require(ArchiveCapability::NewFolder)?;
    }
    super::editing::validate_names(snapshot, edits, super::editing::Reserved::NONE, cancel)?;
    super::editing::check_new_folders(snapshot, edits, cancel)?;
    super::editing::check_staged_files(snapshot, edits, cancel)?;
    if destination.as_os_str().is_empty() {
        return Err(ArchiveError::InvalidDestination(
            "choose an archive filename under an existing parent".into(),
        ));
    }
    let mut destination = if destination.is_absolute() {
        destination.to_owned()
    } else {
        std::env::current_dir()?.join(destination)
    };
    if publication == Publication::ReplaceExisting {
        let mut files = SourceFiles::of(snapshot);
        // A save can replace the file that was opened, and the provider takes
        // it for that. The other files are still needed after it.
        if !(snapshot.location.as_ref()).is_some_and(super::source::SourceLocation::is_nested) {
            files = files.without(snapshot.path());
        }
        files.refuse_path(&destination)?;
    }
    // Save through a symbolic link replaces the file it names and keeps the
    // link. The provider still confirms that file is the opened source.
    if publication == Publication::ReplaceSource
        && std::fs::symlink_metadata(&destination).is_ok_and(|metadata| metadata.is_symlink())
    {
        destination = std::fs::canonicalize(&destination)
            .map_err(|error| super::source::look_failed(&destination, true, error))?;
    }
    Ok((destination, publication))
}

/// Reopen the archive at the snapshot's path with the snapshot's filename
/// policy. Returns the new snapshot only when its metadata revision (source
/// length, central and local headers, footer) is unchanged, so entry IDs and
/// staged edits still apply. Payload bytes are checked by CRC when they are
/// read or saved. Any difference, a missing file, or one that no longer
/// parses is `SourceChanged`. Other open failures (permissions, a sharing
/// violation, limits) are returned as they are, because they do not show
/// that the contents changed.
pub fn revalidate_archive(
    snapshot: &ArchiveSnapshot,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
) -> Result<ArchiveSnapshot, ArchiveError> {
    revalidate_archive_with_progress(snapshot, limits, cancel, &OpenProgressSink::default())
}

/// [`revalidate_archive`], reporting to `progress` how far the open has come.
pub fn revalidate_archive_with_progress(
    snapshot: &ArchiveSnapshot,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    progress: &OpenProgressSink,
) -> Result<ArchiveSnapshot, ArchiveError> {
    let layer = snapshot
        .location
        .as_ref()
        .and_then(super::source::SourceLocation::current);
    if snapshot
        .location
        .as_ref()
        .is_some_and(super::source::SourceLocation::is_nested)
    {
        return Err(ArchiveError::Unsupported(
            "an archive inside another archive is reopened from the enclosing archive".into(),
        ));
    }
    if snapshot.is_lent() {
        return Err(ArchiveError::Unsupported(
            "a stream a preview host lent cannot be opened again; the host lends it anew".into(),
        ));
    }
    let budget = super::source::TraversalBudget::new(
        super::source::TraversalLimits {
            max_depth: 0,
            max_read_bytes: limits.max_read_bytes,
            max_metadata_bytes: limits.max_metadata_bytes,
            time_limit: limits.operation_timeout,
            ..super::source::TraversalLimits::default()
        },
        cancel,
    );
    let mut request = super::source::OpenRequest::new(&snapshot.policy, limits, &budget);
    request.open_as = layer.map(|layer| layer.interpretation.id.as_str());
    request.progress = progress.clone();
    let numbered = layer.is_some_and(|layer| {
        layer
            .interpretation
            .id
            .starts_with(super::source::SPLIT_PREFIX)
    });
    request.in_place = numbered
        && snapshot
            .origin
            .as_ref()
            .is_some_and(|origin| origin.source.in_place_set().is_some());
    // An archive read from one file that now asks for others, as the last
    // file of a split ZIP does (#491), is another file. A set that asks
    // for a missing file still says which.
    let one_file = snapshot.session.source_length().is_none() && !numbered;
    let current = match builtin_registry().open_request(snapshot.path(), &request) {
        Ok(current) => current,
        Err(
            ArchiveError::InvalidArchive(_)
            | ArchiveError::Unsupported(_)
            | ArchiveError::UnsupportedLayout(_)
            | ArchiveError::InterpretationRequired { .. },
        ) => {
            return Err(ArchiveError::SourceChanged);
        }
        Err(ArchiveError::MissingSidecar { .. } | ArchiveError::SidecarDenied { .. })
            if one_file =>
        {
            return Err(ArchiveError::SourceChanged);
        }
        Err(error) => return Err(super::source::look_failed(snapshot.path(), true, error)),
    };
    if current.metadata_revision != snapshot.metadata_revision
        || current.entries.len() != snapshot.entries.len()
        || current.capabilities() != snapshot.capabilities()
    {
        return Err(ArchiveError::SourceChanged);
    }
    Ok(current)
}

pub fn save_without_entries(
    snapshot: &ArchiveSnapshot,
    removed: &BTreeSet<EntryId>,
    destination: &Path,
    limits: &StreamLimits,
    cancel: &CancellationToken,
) -> Result<SavedArchive, ArchiveError> {
    save_archive_copy(
        snapshot,
        ArchiveEdits {
            removed,
            renamed: &Renames::new(),
            utf8: &Utf8Conversions::new(),
            archive_comment: None,
            new_folders: &super::NewFolders::new(),
            files: &super::NO_STAGED_FILES,
        },
        destination,
        limits,
        cancel,
    )
}

impl ArchiveSnapshot {
    /// The most bytes of UTF-8 a new archive comment may have here: 65,535
    /// for ZIP, the 256 KB official RAR writes for RAR 5 and RAR 2.9 to 4,
    /// and what the comment block holds for RAR 1.5 and 2.0. `None` where
    /// the comment cannot be edited.
    pub fn archive_comment_limit(&self) -> Option<usize> {
        self.session.archive_comment_limit()
    }

    /// Give this document's session the password the user typed for its
    /// encrypted entries; see [`ArchiveSession::unlock`]. Every snapshot of
    /// the document shares it until the document closes. Blocking: a
    /// format's password check derives a key, so call it off the UI thread.
    pub fn unlock(
        &self,
        password: &ArchivePassword,
        entry: Option<EntryId>,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        cancel.check()?;
        self.session.unlock(password, entry, cancel)
    }

    /// Check a supplied password before a suspended extraction may write.
    pub fn unlock_for_extraction(
        &self,
        password: &ArchivePassword,
        entry: Option<EntryId>,
        limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        cancel.check()?;
        self.session
            .unlock_for_extraction(password, entry, limits, cancel)
    }

    /// Refuse a wrong password before an extraction of `selection` makes any
    /// output. A format without a check value, such as 7z, takes a password
    /// on trust, so one remembered for an earlier archive at this path would
    /// otherwise show only in files that are already written.
    #[cfg(target_os = "macos")]
    pub fn check_held_password(
        &self,
        selection: &super::ExtractionSelection,
        limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        use super::ExtractionSelection;
        cancel.check()?;
        let entries = match selection {
            ExtractionSelection::All => None,
            ExtractionSelection::Entries(ids) | ExtractionSelection::ExactEntries(ids) => {
                Some(ids.as_slice())
            }
        };
        self.session.check_held_password(entries, limits, cancel)
    }

    /// Whether a successful `unlock_for_extraction` proves the supplied
    /// password without needing a later read from the shared session.
    #[cfg(target_os = "macos")]
    pub fn verifies_extraction_password(&self) -> bool {
        self.session.verifies_extraction_password()
    }

    /// What the document's session knows about its password.
    pub fn password_status(&self) -> PasswordStatus {
        self.session.password_status()
    }

    /// What recovery data can do for the archive: Archive > Repair Archive
    /// needs its record, Archive > Rebuild Volumes a volume set.
    pub fn recovery_data(&self) -> RecoveryData {
        self.session.recovery_data()
    }

    /// Whether `entry` failed to decode in a format that does not mark
    /// encrypted entries, so that a password may be missing.
    pub fn may_need_password(&self, entry: EntryId) -> bool {
        self.session.may_need_password(entry)
    }

    /// The user was asked for the password that [`Self::may_need_password`]
    /// suggests. Without one the entry is read as it is, until it fails
    /// again.
    pub fn password_was_asked(&self) {
        self.session.password_was_asked();
    }

    /// Forget a password that an entry read has shown to be wrong; see
    /// [`ArchiveSession::forget_password`].
    pub fn forget_password(&self) {
        self.session.forget_password();
    }

    /// The password to open this file again with, for Revert or Reopen.
    /// It shares the session's buffer rather than copying it.
    pub fn password_for_reopen(&self) -> Option<ArchivePassword> {
        self.session.password_for_reopen()
    }

    /// Whether `access` to entry `id` is available, from the metadata the
    /// document retains. It reads no file, so an interface may ask it while
    /// drawing; the operations that read entries check that the files
    /// behind the document are unchanged when they start.
    pub fn check_entry(&self, access: EntryAccess, id: EntryId) -> Result<(), ArchiveError> {
        self.require(access.capability())?;
        self.entry(id).ok_or(ArchiveError::EntryNotFound(id))?;
        self.session.check_entry(access, id)
    }

    /// The file with the data that some entries lack, when the user can choose
    /// it. The archive is open without it, and the other entries can be read.
    pub fn missing_source(&self) -> Option<MissingSource> {
        self.session.missing_source()
    }

    /// Whether a direct, partial preview is available without reading
    /// any more archive bytes to answer.
    pub fn supports_preview_range(&self, id: EntryId) -> bool {
        self.check_entry(EntryAccess::Preview, id).is_ok()
            && self.session.supports_preview_range(id)
    }

    /// Whether a preview of entry `id` under `limits` stays within them for
    /// everything except the entry's own sizes: the whole-archive recheck a
    /// ZIP preview does, or the earlier entries a solid RAR entry needs
    /// decoded. A caller that previews without being asked, such as on a
    /// selection change, asks this first and offers Load Preview instead.
    pub fn preview_within(&self, id: EntryId, limits: &ArchiveLimits) -> bool {
        self.session.preview_within(id, limits)
    }

    /// How many bytes of archive files opening it read, or `None` when its
    /// provider does not count them. For an archive opened through
    /// detection this is the whole open: detection, each provider attempt
    /// and private copy, and for an archive inside another the opens of
    /// every archive it is inside, so a caller can charge the whole chain
    /// to a read limit it shares with what follows.
    pub fn bytes_read_opening(&self) -> Option<u64> {
        self.origin
            .as_ref()
            .and_then(|origin| origin.opened_read)
            .or_else(|| self.session.bytes_read_opening())
    }

    /// The limits a save of this archive takes from the ZIP write profile
    /// `profile`: the profile for a ZIP, none for a RAR or TAR, which the
    /// profile does not cover.
    pub fn save_limits(&self, profile: &StreamLimits) -> StreamLimits {
        self.session.save_limits(profile)
    }
}
