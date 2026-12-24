//! Opening a source through detection, and an entry of an open archive as
//! an archive of its own (#53).
//!
//! Each open uses the caller's [`TraversalBudget`]. Nested opens read a
//! validated partition in place when possible, or decode the selected
//! entry into a [`Spool`]. They never unpack the entire parent archive.
//! A layer inside another archive, or after a program, is read-only:
//! saving it back through the enclosing archive is #54.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::super::provider::{OpenedAt, SourceStamp, launch_services_opened, now_nanos};
use super::super::registry::{
    ArchiveContents, ArchivePlacement, OpenedArchive, ProviderRegistry, ProviderSource,
    RegisteredProvider, refuse_encrypted, snapshot_id, unrecognized, validate_entry_ids,
};
use super::super::{
    ArchiveCapabilities, ArchiveError, ArchiveLimits, ArchivePassword, ArchiveSnapshot,
    DecoderMemory, EntryId, EntryKind, FilenamePolicy, OpenPhase, OpenProgress, OpenProgressSink,
    StreamProgress, UnsupportedLayout,
};
use super::detect::{Confidence, Route};
use super::{
    Detection, FileKey, HostFile, Interpretation, ReadMeter, ReadSource, SidecarAccess,
    SidecarPolicy, SidecarResolver, SourceCursor, SourceLayer, SourceSlice, SpoolWriter,
    TraversalBudget, TraversalLimits, detect,
};

/// What to open and under which budget.
#[derive(Clone, Debug)]
pub struct OpenRequest<'a> {
    pub policy: &'a FilenamePolicy,
    /// The limits of each provider call, narrowed to what the traversal
    /// has left.
    pub limits: &'a ArchiveLimits,
    /// The traversal's budget, owned by the caller and shared by every
    /// layer it opens.
    pub budget: &'a TraversalBudget,
    /// The interpretation to open, by ID (`zip@4096`), format, label or
    /// provider; the default interpretation when `None`.
    pub open_as: Option<&'a str>,
    pub password: Option<&'a ArchivePassword>,
    /// The most one private copy may hold; the traversal's remaining
    /// temporary disk when `None`.
    pub spool_limit: Option<u64>,
    /// What the parent's decoders may take to copy the entry for
    /// [`open_nested`], when it differs from what the child's own open may
    /// take (`limits`): the desktop copies with the memory the user agreed
    /// to for the parent and opens the child with the child's own. The
    /// same as `limits` when `None`.
    pub copy_memory: Option<DecoderMemory>,
    /// Where the provider reports how far the open of the chosen
    /// interpretation has come.
    pub progress: OpenProgressSink,
    /// What the files the selected archive needs beside it, such as its
    /// other volumes, may be resolved from: plain names in the selected
    /// file's folder, and the files the user chose for a name (#84). The
    /// selected file's folder alone when `None`.
    pub sidecars: Option<&'a SidecarPolicy>,
    /// Whether the budget's limits are an open's defaults rather than ones
    /// the caller set, as a script does. Work the user started by opening
    /// a file, such as joining a split's parts, is held to limits the
    /// caller set, and not to defaults.
    pub(in crate::archive) default_limits: bool,
    /// The most a private copy of a stream a preview host lent may hold,
    /// for a format whose provider reads only files (#94); 0 refuses any
    /// copy. The copy has a budget of its own: this size, as much temporary
    /// disk, and the time the open has left.
    pub(in crate::archive) lent_copy: u64,
}

impl<'a> OpenRequest<'a> {
    pub fn new(
        policy: &'a FilenamePolicy,
        limits: &'a ArchiveLimits,
        budget: &'a TraversalBudget,
    ) -> Self {
        Self {
            policy,
            limits,
            budget,
            open_as: None,
            password: None,
            spool_limit: None,
            copy_memory: None,
            progress: OpenProgressSink::default(),
            sidecars: None,
            default_limits: false,
            lent_copy: 0,
        }
    }

    pub(in crate::archive) fn spool_limit(&self) -> u64 {
        self.spool_limit
            .unwrap_or(u64::MAX)
            .min(self.budget.remaining_temp())
    }
}

/// Where an opened archive was read from: the file the user selected and
/// each layer from it down to this archive.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SourceLocation {
    /// The selected file, for display.
    pub file: String,
    /// Outermost first; the last layer is this archive.
    pub layers: Vec<SourceLayerInfo>,
}

/// One layer of a [`SourceLocation`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SourceLayerInfo {
    /// The entry of the layer before that holds this one; `None` for the
    /// selected file.
    pub entry: Option<LayerEntry>,
    /// How the layer's bytes were read.
    pub interpretation: Interpretation,
    /// The format variant the provider opened, such as `zip64`.
    pub format: String,
    /// Why saving is turned off at this layer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_only: Option<String>,
    /// The other valid interpretations of the same bytes, for Open As.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub alternatives: Vec<Interpretation>,
}

/// The entry a nested layer was opened from, with its parent's identity:
/// two entries with the same display path keep their own IDs.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct LayerEntry {
    pub entry_id: EntryId,
    /// The entry's name as the parent displays it.
    pub name: String,
    pub parent_snapshot: String,
    pub parent_revision: String,
    pub parent_provider: String,
    /// The entry was encrypted in its parent, or the parent's list of
    /// files was: this layer, and every layer inside it, was decrypted to
    /// be read. Kept for the desktop's temporary copies; `info --json`
    /// does not report it.
    #[serde(skip)]
    pub encrypted: bool,
}

impl SourceLocation {
    /// The number of layers inside the selected file.
    pub fn depth(&self) -> usize {
        self.layers.len().saturating_sub(1)
    }

    pub fn is_nested(&self) -> bool {
        self.depth() > 0
    }

    pub fn current(&self) -> Option<&SourceLayerInfo> {
        self.layers.last()
    }

    /// The selected file's name and each entry down to this archive,
    /// joined by `separator`, as in "outer.zip › docs/inner.zip".
    pub fn nesting_path(&self, separator: &str) -> String {
        let file = Path::new(&self.file).file_name().map_or_else(
            || self.file.clone(),
            |name| name.to_string_lossy().into_owned(),
        );
        let mut path = file;
        for layer in &self.layers {
            if let Some(entry) = &layer.entry {
                path.push_str(separator);
                path.push_str(&entry.name);
            }
        }
        path
    }

    /// Why this archive cannot be saved, when it cannot.
    pub fn read_only_reason(&self) -> Option<&str> {
        self.current()?.read_only.as_deref()
    }
}

/// How many times opening a selected file reads it in all when Launch
/// Services records the open meanwhile. A stamp includes the change time,
/// which moves with a file's permissions and extended attributes too, and
/// macOS records in one the date Launch Services opened a file for an
/// application (Finder, the Dock or `open`), sometimes just as ArcForge
/// reads it. That happens once, so the next reading sees a still file. Any
/// other change, such as of a file still being written, fails at once.
const OPEN_ATTEMPTS: u32 = 3;

/// Open the file the user selected, through detection, under the
/// request's budget. When the open fails on a change and the files it read
/// changed only by Launch Services' record of the open
/// ([`launch_services_opened`]), the file is read again from the start, at
/// most [`OPEN_ATTEMPTS`] times in all.
pub(in crate::archive) fn open_host(
    registry: &ProviderRegistry,
    path: &Path,
    request: &OpenRequest<'_>,
) -> Result<ArchiveSnapshot, ArchiveError> {
    request.budget.check()?;
    request
        .policy
        .validate()
        .map_err(ArchiveError::Unsupported)?;
    let metadata = std::fs::metadata(path)?;
    if !metadata.is_file() {
        return Err(ArchiveError::Unsupported(
            "source is not a regular file".into(),
        ));
    }
    // The snapshot counts everything the open read: detection, each
    // attempt, a private copy and, for a split, the readings tried.
    let before = request.budget.usage().read_bytes;
    // Launch Services records the date of the open the user asked for, so
    // every attempt, and an open inside this one, counts from the first,
    // and every stamp they keep learns that start once the outermost open
    // returns.
    let outer = open_opened_at();
    let started = open_started().or_else(now_nanos);
    let opened_at = outer.clone().unwrap_or_default();
    let mut attempt = 1;
    let snapshot = loop {
        // The selected file as it is before the attempt, and every file
        // the attempt opens, the other volumes of a set among them, as it
        // was when first opened.
        let selected = Stamped::at(path).ok();
        let watch = OpenWatch::start(started, opened_at.clone());
        // A file named as a numbered part of a byte split may be one, or a
        // file of its own that happens to have such a name.
        let opened = match super::SplitName::parse(path) {
            Some(split) => open_named_part(registry, path, &split, request),
            None => open_file(registry, path, request),
        };
        let watched = watch.finish();
        match opened {
            Err(ArchiveError::SourceChanged) if attempt < OPEN_ATTEMPTS => {
                #[cfg(test)]
                test_step(OpenStep::Changed);
                request.budget.check()?;
                // Nothing of a failed attempt is kept, so the file is read
                // again as it is now, under the same budget.
                if !only_launch_services_moved(
                    selected.iter().chain(&watched.files),
                    started.as_slice(),
                ) {
                    return Err(ArchiveError::SourceChanged);
                }
                attempt += 1;
            }
            opened => break opened?,
        }
    };
    if outer.is_none()
        && let Some(started) = started
    {
        opened_at.set(started);
    }
    let read = request.budget.usage().read_bytes.saturating_sub(before);
    Ok(snapshot.with_opened_read(read).with_opened_at(opened_at))
}

/// A file an open read: its path, identity and stamp when the open first
/// opened it. The identity is kept without holding the file open, since a
/// set may have hundreds of volumes.
#[derive(Debug)]
struct Stamped {
    path: PathBuf,
    key: FileKey,
    stamp: SourceStamp,
}

/// What changed of a [`Stamped`] file since.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Moved {
    Nothing,
    /// Only Launch Services' record of the open.
    LaunchServices,
    /// Its identity, length or modification time, or it is gone.
    File,
}

impl Stamped {
    /// The regular file at `path` as it is now.
    fn at(path: &Path) -> Result<Self, ArchiveError> {
        let file = super::open_regular(path)?;
        Ok(Self {
            path: path.to_owned(),
            key: FileKey::of(&file)?,
            stamp: SourceStamp::of(&file)?,
        })
    }

    /// What changed since, for an open that started at `opened`.
    fn moved(&self, opened: &[i128]) -> Moved {
        let Ok(file) = super::open_regular(&self.path) else {
            return Moved::File;
        };
        let (Ok(key), Ok(stamp)) = (FileKey::of(&file), SourceStamp::of(&file)) else {
            return Moved::File;
        };
        if key != self.key {
            Moved::File
        } else if stamp == self.stamp {
            Moved::Nothing
        } else if launch_services_opened(&file, opened, &self.stamp, &stamp) {
            Moved::LaunchServices
        } else {
            Moved::File
        }
    }
}

/// Whether the change an attempt failed on can be only Launch Services'
/// record of the open that started at `opened`: every file it read is
/// unchanged or changed only by that record, and at least one changed.
fn only_launch_services_moved<'a>(
    read: impl IntoIterator<Item = &'a Stamped>,
    opened: &[i128],
) -> bool {
    let mut recorded = false;
    for file in read {
        match file.moved(opened) {
            Moved::File => return false,
            Moved::LaunchServices => recorded = true,
            Moved::Nothing => {}
        }
    }
    recorded
}

/// What an attempt of an open on this thread opened.
#[derive(Debug, Default)]
struct Watched {
    /// Each host file, as it was when first opened.
    files: Vec<Stamped>,
    /// When the open started, in nanoseconds since 1970.
    started: Option<i128>,
    /// What every stamp the open keeps learns when it returns.
    opened: OpenedAt,
}

thread_local! {
    /// What the open on this thread opened while an [`OpenWatch`] runs.
    static WATCHED: std::cell::RefCell<Option<Watched>> =
        const { std::cell::RefCell::new(None) };
}

/// Records each host file opened on this thread and when the open started,
/// until it is finished or dropped. The opens of one attempt run on the
/// thread that started it.
struct OpenWatch {
    outer: Option<Watched>,
}

impl OpenWatch {
    fn start(started: Option<i128>, opened: OpenedAt) -> Self {
        let watched = Watched {
            files: Vec::new(),
            started,
            opened,
        };
        Self {
            outer: WATCHED.with(|cell| cell.borrow_mut().replace(watched)),
        }
    }

    /// What the attempt opened since the watch started.
    fn finish(self) -> Watched {
        WATCHED
            .with(|watched| watched.borrow_mut().take())
            .unwrap_or_default()
    }
}

impl Drop for OpenWatch {
    fn drop(&mut self) {
        let outer = self.outer.take();
        WATCHED.with(|watched| *watched.borrow_mut() = outer);
    }
}

/// When the open running on this thread started, in nanoseconds since
/// 1970.
fn open_started() -> Option<i128> {
    WATCHED.with(|watched| {
        watched
            .borrow()
            .as_ref()
            .and_then(|watched| watched.started)
    })
}

/// What the stamps of the open running on this thread learn when it
/// returns.
pub(in crate::archive) fn open_opened_at() -> Option<OpenedAt> {
    WATCHED.with(|watched| {
        watched
            .borrow()
            .as_ref()
            .map(|watched| watched.opened.clone())
    })
}

/// Note that an open on this thread opened `file` from `path` and stamped
/// it with `stamp`, for the watch that runs, if any.
pub(super) fn opened_host_file(path: &Path, file: &File, stamp: &SourceStamp) {
    WATCHED.with(|watched| {
        let mut watched = watched.borrow_mut();
        let Some(Watched { files, .. }) = watched.as_mut() else {
            return;
        };
        if files.iter().any(|known| known.path == path) {
            return;
        }
        // A file whose identity cannot be read is left out: a change on it
        // is not taken for a change of status.
        if let Ok(key) = FileKey::of(file) {
            files.push(Stamped {
                path: path.to_owned(),
                key,
                stamp: stamp.clone(),
            });
        }
    });
    #[cfg(test)]
    test_step(OpenStep::Opened(path));
}

/// A step of an open that a test can act on.
#[cfg(test)]
#[derive(Clone, Copy, Debug)]
pub(in crate::archive) enum OpenStep<'a> {
    /// A host file was opened and stamped: what changes now changes while
    /// the open reads it.
    Opened(&'a Path),
    /// An attempt failed on a change, before the open decides whether to
    /// read the file again.
    Changed,
}

#[cfg(test)]
type OpenStepHook = Box<dyn FnMut(OpenStep<'_>)>;

#[cfg(test)]
thread_local! {
    static TEST_OPEN_STEP: std::cell::RefCell<Option<OpenStepHook>> =
        const { std::cell::RefCell::new(None) };
}

/// Run the hook of this thread. It is taken out while it runs, so an open
/// it starts runs without it.
#[cfg(test)]
fn test_step(step: OpenStep<'_>) {
    let Some(mut hook) = TEST_OPEN_STEP.with(|cell| cell.borrow_mut().take()) else {
        return;
    };
    hook(step);
    TEST_OPEN_STEP.with(|cell| {
        let mut cell = cell.borrow_mut();
        if cell.is_none() {
            *cell = Some(hook);
        }
    });
}

/// Removes the hook of this thread when dropped.
#[cfg(test)]
#[must_use]
pub(in crate::archive) struct OpenStepGuard(());

#[cfg(test)]
impl Drop for OpenStepGuard {
    fn drop(&mut self) {
        TEST_OPEN_STEP.with(|cell| *cell.borrow_mut() = None);
    }
}

/// Run `hook` at each step of the opens on this thread until the guard is
/// dropped.
#[cfg(test)]
pub(in crate::archive) fn on_open_step_for_tests(
    hook: impl FnMut(OpenStep<'_>) + 'static,
) -> OpenStepGuard {
    TEST_OPEN_STEP.with(|cell| *cell.borrow_mut() = Some(Box::new(hook)));
    OpenStepGuard(())
}

/// Open the selected file itself, through detection. A file of a split
/// ZIP opens the set it belongs to (#491).
fn open_file(
    registry: &ProviderRegistry,
    path: &Path,
    request: &OpenRequest<'_>,
) -> Result<ArchiveSnapshot, ArchiveError> {
    let host = HostFile::open_selected(path)?;
    let path = host.path().to_owned();
    let name = file_name(&path);
    let source: Arc<dyn ReadSource> = Arc::new(host);
    // A split ZIP's `name.z02` may start with any bytes, even another
    // format's signature: its name and the set's files beside it say what
    // it is. A `name.zip` or a `name.z01` shows it in its own bytes.
    let numbered = request.open_as.is_none()
        && super::split_zip::SetName::parse(&path).is_some_and(|set| set.numbered())
        && {
            let folder = request
                .sidecars
                .cloned()
                .unwrap_or_else(|| SidecarPolicy::siblings_of(&path));
            super::layout::recognize(&source, &name, Some(&folder), request.budget)?
                == Some(UnsupportedLayout::SplitZip)
        };
    let opened = if numbered {
        Err(ArchiveError::UnsupportedLayout(UnsupportedLayout::SplitZip))
    } else {
        open_detected(registry, source, &name, &path, None, request)
    };
    match opened {
        Err(ArchiveError::UnsupportedLayout(UnsupportedLayout::SplitZip)) => {
            open_split_zip(registry, &path, request)
        }
        opened => opened,
    }
}

/// Open the split ZIP the selected file belongs to, its files read where
/// they are. A file that is not named as a split ZIP's file is refused as
/// a layout ArcForge does not read, since its other files cannot be found.
fn open_split_zip(
    registry: &ProviderRegistry,
    path: &Path,
    request: &OpenRequest<'_>,
) -> Result<ArchiveSnapshot, ArchiveError> {
    let Some((set, charge)) = super::split_zip::open_set(
        path,
        request.sidecars,
        request.limits,
        request.budget,
        &request.progress,
    )?
    else {
        return Err(ArchiveError::UnsupportedLayout(UnsupportedLayout::SplitZip));
    };
    let name = set.name().to_owned();
    let source: Arc<dyn ReadSource> = Arc::new(set);
    let snapshot = open_detected(registry, source, &name, path, None, request)?;
    // The snapshot holds the directory now. An open that failed gives its
    // charge back, so a reading started again charges it once.
    charge.keep();
    Ok(snapshot)
}

/// The Open As choice that reads a split's parts joined (#84). The
/// interpretations of the joined bytes have IDs with [`SPLIT_PREFIX`]
/// before theirs, such as `split:zip@0`, so a choice says which bytes it
/// reads; any other choice reads the selected file alone.
pub const SPLIT_CHOICE: &str = "split";
pub const SPLIT_PREFIX: &str = "split:";

/// What an Open As choice asks of a file named as a split's part: `None`
/// for the file alone, `Some(None)` for the joined parts by default, and
/// `Some(Some(id))` for one interpretation of them.
fn split_choice(choice: &str) -> Option<Option<&str>> {
    if choice.eq_ignore_ascii_case(SPLIT_CHOICE) {
        return Some(None);
    }
    let (head, rest) = choice.split_at_checked(SPLIT_PREFIX.len())?;
    head.eq_ignore_ascii_case(SPLIT_PREFIX)
        .then_some((!rest.is_empty()).then_some(rest))
}

/// Open a file named as part `split.index` of a split: its parts joined,
/// when they make an archive, or else the file alone, unless the request
/// chooses one. A real error of either, such as a password the archive
/// needs, is reported as it is; when neither is an archive, the reason the
/// parts did not make one is, such as the part that is missing. The way
/// not taken is offered for Open As when it exists.
fn open_named_part(
    registry: &ProviderRegistry,
    path: &Path,
    split: &super::SplitName,
    request: &OpenRequest<'_>,
) -> Result<ArchiveSnapshot, ArchiveError> {
    let chosen = request.open_as.map(split_choice);
    if let Some(None) = chosen {
        // An interpretation of the file itself: nothing is joined.
        let snapshot = open_file(registry, path, request)?;
        let offered = match super::split::open_split(path, split, request.sidecars, request.budget)
        {
            Ok(joined) => (joined.joined_parts() > 1).then(|| split_interpretation(&joined)),
            Err(ArchiveError::Cancelled) => return Err(ArchiveError::Cancelled),
            Err(_) => None,
        };
        return Ok(offer(snapshot, offered));
    }
    let joined = super::split::open_split(path, split, request.sidecars, request.budget);
    if let Some(Some(inner)) = chosen {
        let snapshot = open_joined(registry, joined?, split, path, inner, request)?;
        let alone = file_interpretations(registry, path, request)?;
        return Ok(alone
            .into_iter()
            .fold(snapshot, |snapshot, choice| offer(snapshot, Some(choice))));
    }
    let (split_error, offered) = match joined {
        // A part with no others beside it is the file's own bytes.
        Ok(joined) if joined.joined_parts() < 2 => return open_file(registry, path, request),
        Ok(joined) => {
            let offered = split_interpretation(&joined);
            match open_joined(registry, joined, split, path, None, request) {
                Ok(snapshot) => {
                    // An archive that ends inside the selected file reads
                    // the same alone: the files after it are not its
                    // parts, so the file opens alone, editable, and the
                    // parts joined stay an Open As choice.
                    match open_file(registry, path, request) {
                        Ok(alone) if same_entries(&alone, &snapshot) => {
                            return Ok(offer(alone, Some(offered)));
                        }
                        Err(ArchiveError::Cancelled) => return Err(ArchiveError::Cancelled),
                        _ => {}
                    }
                    let alone = file_interpretations(registry, path, request)?;
                    return Ok(alone
                        .into_iter()
                        .fold(snapshot, |snapshot, choice| offer(snapshot, Some(choice))));
                }
                Err(error) if not_an_archive(&error) => (error, Some(offered)),
                Err(error) => return Err(error),
            }
        }
        Err(
            error @ (ArchiveError::MissingSidecar { .. }
            | ArchiveError::SidecarDenied { .. }
            | ArchiveError::InvalidArchive(_)),
        ) => (error, None),
        Err(error) => return Err(error),
    };
    match open_file(registry, path, request) {
        Ok(snapshot) => Ok(offer(snapshot, offered)),
        Err(error) if not_an_archive(&error) => Err(split_error),
        Err(error) => Err(error),
    }
}

/// The ways the selected file alone could be read, for Open As beside its
/// joined parts. A file that cannot be read offers none.
fn file_interpretations(
    registry: &ProviderRegistry,
    path: &Path,
    request: &OpenRequest<'_>,
) -> Result<Vec<Interpretation>, ArchiveError> {
    let Ok(host) = HostFile::open_selected(path) else {
        return Ok(Vec::new());
    };
    let source: Arc<dyn ReadSource> = Arc::new(host);
    match detect(
        registry,
        &source,
        &file_name(path),
        request.budget,
        request.limits,
    ) {
        Ok(detection) => Ok(detection.interpretations),
        Err(ArchiveError::Cancelled) => Err(ArchiveError::Cancelled),
        Err(_) => Ok(Vec::new()),
    }
}

/// Whether two openings list the same records: the same raw names,
/// kinds, sizes and checks in the same order.
fn same_entries(alone: &ArchiveSnapshot, joined: &ArchiveSnapshot) -> bool {
    alone.capabilities().provider == joined.capabilities().provider
        && alone.entries.len() == joined.entries.len()
        && alone.entries.iter().zip(&joined.entries).all(|(a, b)| {
            a.raw_name_hex == b.raw_name_hex
                && a.kind == b.kind
                && a.size == b.size
                && a.compressed_size == b.compressed_size
                && a.crc32 == b.crc32
        })
}

/// Whether `error` says only that the bytes are not an archive ArcForge
/// reads, so another reading of them may be.
fn not_an_archive(error: &ArchiveError) -> bool {
    matches!(
        error,
        ArchiveError::InvalidArchive(_) | ArchiveError::Unsupported(_)
    )
}

/// Open a split's joined parts, by default or as interpretation `inner`
/// of them, and give their interpretations [`SPLIT_PREFIX`].
fn open_joined(
    registry: &ProviderRegistry,
    joined: super::JoinedSource,
    split: &super::SplitName,
    path: &Path,
    inner: Option<&str>,
    request: &OpenRequest<'_>,
) -> Result<ArchiveSnapshot, ArchiveError> {
    let prefixed = |mut interpretation: Interpretation| {
        interpretation.id.insert_str(0, SPLIT_PREFIX);
        interpretation
    };
    let mut joined_request = request.clone();
    joined_request.open_as = inner;
    let source: Arc<dyn ReadSource> = Arc::new(joined);
    match open_detected(
        registry,
        source,
        &split.joined(),
        path,
        None,
        &joined_request,
    ) {
        Ok(mut snapshot) => {
            if let Some(layer) = snapshot
                .location
                .as_mut()
                .and_then(|location| location.layers.last_mut())
            {
                layer.interpretation = prefixed(layer.interpretation.clone());
                layer.alternatives = std::mem::take(&mut layer.alternatives)
                    .into_iter()
                    .map(prefixed)
                    .collect();
            }
            Ok(snapshot)
        }
        Err(ArchiveError::InterpretationRequired {
            interpretations,
            choice,
        }) => Err(ArchiveError::InterpretationRequired {
            interpretations: interpretations.into_iter().map(prefixed).collect(),
            choice: choice.map(|choice| format!("{SPLIT_PREFIX}{choice}")),
        }),
        Err(error) => Err(error),
    }
}

/// The Open As choice of a split's parts joined.
fn split_interpretation(joined: &super::JoinedSource) -> Interpretation {
    Interpretation {
        id: SPLIT_CHOICE.into(),
        format: "split-volumes".into(),
        label: "Split".into(),
        provider: SPLIT_CHOICE.into(),
        offset: 0,
        length: joined.len(),
        confidence: Confidence::Name,
        evidence: format!(
            "named as a numbered part; {} parts join into {} bytes",
            joined.joined_parts(),
            joined.len()
        ),
        route: Route::Window,
    }
}

/// `snapshot` with `offered` among its Open As choices.
fn offer(mut snapshot: ArchiveSnapshot, offered: Option<Interpretation>) -> ArchiveSnapshot {
    if let Some(offered) = offered
        && let Some(layer) = snapshot
            .location
            .as_mut()
            .and_then(|location| location.layers.last_mut())
    {
        layer.alternatives.push(offered);
    }
    snapshot
}

/// The parent side of a nested open.
#[derive(Clone)]
pub(in crate::archive) struct Parent<'a> {
    snapshot: &'a ArchiveSnapshot,
    entry: LayerEntry,
}

/// Only a provider that advertises the exact ID can opt in. In particular,
/// a file name or an unrelated signature never selects a headerless stream.
fn explicit_reader(
    registry: &ProviderRegistry,
    choice: &str,
    length: u64,
) -> Option<(Detection, RegisteredProvider)> {
    let choice = choice.strip_suffix("@0").unwrap_or(choice);
    registry.providers().find_map(|provider| {
        let descriptor = &provider.descriptor;
        let format = descriptor
            .variants
            .iter()
            .find(|variant| variant.id.eq_ignore_ascii_case(choice))?;
        let adapter = provider.adapter.explicit_reader(&format.id)?;
        let interpretation = Interpretation {
            id: format!("{}@0", format.id),
            format: format.id.clone(),
            label: format.label.clone(),
            provider: descriptor.id.clone(),
            offset: 0,
            length,
            confidence: Confidence::Explicit,
            evidence: "Explicitly selected, not detected from the contents.".into(),
            route: Route::Window,
        };
        Some((
            Detection {
                length,
                program: None,
                interpretations: vec![interpretation],
                default: None,
            },
            RegisteredProvider {
                adapter,
                descriptor: descriptor.clone(),
            },
        ))
    })
}

/// Detect `source` and open the chosen interpretation.
pub(in crate::archive) fn open_detected(
    registry: &ProviderRegistry,
    source: Arc<dyn ReadSource>,
    name: &str,
    selected: &Path,
    parent: Option<Parent<'_>>,
    request: &OpenRequest<'_>,
) -> Result<ArchiveSnapshot, ArchiveError> {
    request.budget.check()?;
    let (detection, explicit) = match request
        .open_as
        .and_then(|choice| explicit_reader(registry, choice, source.len()))
    {
        Some((detection, provider)) => (detection, Some(provider)),
        None => (
            super::detect_with_progress(
                registry,
                &source,
                name,
                request.budget,
                request.limits,
                &request.progress,
            )?,
            None,
        ),
    };
    // A file no format claims may belong to a layout ArcForge recognizes
    // and does not read, such as a split ZIP: say so, rather than that it
    // is not an archive. The selected file, or the parts of a split joined,
    // has the selected file's folder beside it; an entry has none, and
    // neither has a stream a preview host lent: its name is never opened.
    if detection.interpretations.is_empty() {
        let folder = (parent.is_none() && !source.lent()).then(|| {
            request
                .sidecars
                .cloned()
                .unwrap_or_else(|| SidecarPolicy::siblings_of(selected))
        });
        if let Some(layout) =
            super::layout::recognize(&source, name, folder.as_ref(), request.budget)?
        {
            return Err(ArchiveError::UnsupportedLayout(layout));
        }
    }
    let chosen = choose(&detection, request.open_as)?.clone();
    super::super::backends::require_opened(&detection, &chosen)?;
    // What a compressed stream holds opens by default. When its start
    // looked like another format that then cannot be read, such as a TAR
    // damaged before its first member, the file opens as the stream it is.
    // The same holds for an archive whose first members look like a
    // package's: it then opens as the archive it is.
    // A package identified at the program boundary has its own signature.
    // Once recognized, surface a damaged or unsupported installer. The
    // user can still choose the program itself with Open As.
    let contents = chosen.confidence == Confidence::Contents && !chosen.starts_after_program();
    let outer = (request.open_as.is_none()
        && (contents || chosen.confidence == Confidence::Payload))
        .then(|| {
            detection
                .interpretations
                .iter()
                .find(|item| matches!(item.confidence, Confidence::Signature | Confidence::Name))
                .cloned()
        })
        .flatten();
    // Resolve raw choices after detection. An ID and its human-readable
    // label must open the same reader and retain the same alternatives.
    let explicit = if explicit.is_none() && chosen.confidence == Confidence::Explicit {
        let provider = registry
            .provider(&chosen.provider)
            .ok_or_else(unrecognized)?;
        // The source was recognized as the format whose view this is.
        let view = detection
            .interpretations
            .iter()
            .filter(|i| i.provider == chosen.provider && i.confidence == Confidence::Signature)
            .flat_map(|i| provider.adapter.views(&i.format))
            .find(|v| v.format == chosen.format)
            .ok_or_else(unrecognized)?;
        Some(RegisteredProvider {
            adapter: (view.reader)(),
            descriptor: provider.descriptor.clone(),
        })
    } else {
        explicit
    };
    let reader = |item: &Interpretation| {
        explicit
            .as_ref()
            .or_else(|| registry.provider(&item.provider))
            .ok_or_else(|| {
                ArchiveError::Unsupported(format!("provider {} is not registered", item.provider))
            })
    };
    let opened = open_interpretation(
        reader(&chosen)?,
        &source,
        name,
        selected,
        &detection,
        &chosen,
        parent.clone(),
        request,
        None,
    );
    match (opened, outer) {
        (
            Err(ArchiveError::InvalidArchive(reason) | ArchiveError::Unsupported(reason)),
            Some(outer),
        ) if contents => {
            let warning = format!(
                "The archive has the members of a {} but cannot be read as one ({reason}); it opens as the {} it is.",
                chosen.description(),
                outer.description()
            );
            open_interpretation(
                reader(&outer)?,
                &source,
                name,
                selected,
                &detection,
                &outer,
                parent,
                request,
                Some(warning),
            )
        }
        (Err(ArchiveError::InvalidArchive(reason)), Some(stream)) => {
            let warning = format!(
                "The stream holds data that starts like a {} archive but cannot be read as one ({reason}); it opens as one compressed file.",
                chosen.label
            );
            open_interpretation(
                reader(&stream)?,
                &source,
                name,
                selected,
                &detection,
                &stream,
                parent,
                request,
                Some(warning),
            )
        }
        (opened, _) => opened,
    }
}

fn choose<'a>(
    detection: &'a Detection,
    open_as: Option<&str>,
) -> Result<&'a Interpretation, ArchiveError> {
    if let Some(choice) = open_as {
        return detection.find(choice);
    }
    match detection.default {
        Some(index) => Ok(&detection.interpretations[index]),
        None if detection.interpretations.is_empty() => Err(unrecognized()),
        None => Err(ArchiveError::InterpretationRequired {
            interpretations: detection.interpretations.clone(),
            choice: None,
        }),
    }
}

#[allow(clippy::too_many_arguments)]
fn open_interpretation(
    provider: &RegisteredProvider,
    source: &Arc<dyn ReadSource>,
    name: &str,
    selected: &Path,
    detection: &Detection,
    chosen: &Interpretation,
    parent: Option<Parent<'_>>,
    request: &OpenRequest<'_>,
    warning: Option<String>,
) -> Result<ArchiveSnapshot, ArchiveError> {
    let budget = request.budget;

    let whole = chosen.is_whole(source.len());
    // The parts of a split, joined: copied into a private file for the
    // provider, and saved only as a new file.
    let joined = source.joined_parts();
    // Saving writes the archive alone. That keeps the file only when the
    // archive is all of it, or when the provider writes the program back
    // in front of it, as the RAR provider does after a program.
    let mut saveable = whole && chosen.confidence != Confidence::Structure;
    // What the snapshot reads, when it is not the selected file itself.
    let mut origin: Option<Arc<dyn ReadSource>> = None;
    // What a copy read without being charged to the budget.
    let mut uncharged = 0;
    // The count of the handle a provider keeps open, when it is one.
    let mut held = None;
    let through_helper = reads_through_helper(provider);
    let opened = match chosen.route {
        // A format a helper program reads is copied as a TAR first.
        _ if through_helper => {
            let (copy, opened) = open_through_helper(source, chosen, name, request)?;
            origin = Some(copy);
            opened
        }
        Route::AfterProgram { .. } if source.lent() => {
            return Err(ArchiveError::Unsupported(format!(
                "ArcForge reads a {} archive after a program from a file, not from a stream a preview host lends",
                chosen.label
            )));
        }
        Route::AfterProgram { start } => {
            let host = source.host_window().ok_or_else(unrecognized)??;
            held = host.slot;
            let sidecars = match &parent {
                None => Some(sidecar_access(&host.file, selected, request)?),
                Some(_) => None,
            };
            let granted = budget.provider_limits(request.limits)?;
            let source_file = ProviderSource::new(host.path, host.file);
            let meter = source_file.meter.clone();
            let attempt = provider.adapter.open_with_sidecars(
                source_file,
                ArchivePlacement::AfterProgram { start },
                sidecars.as_ref(),
                request.policy,
                &granted,
                budget.cancellation(),
                request.password,
                &request.progress,
            );
            charge_attempt(
                budget,
                &granted,
                source.len(),
                provider.adapter.meters_reads().then_some(&meter),
                attempt.as_ref().ok().and_then(Option::as_ref),
            )?;
            saveable = true;
            attempt?.ok_or_else(unrecognized)?
        }
        Route::Window | Route::ZipWindow { .. } => {
            let selected_window = |mut window: super::SourceWindow| {
                if let Route::ZipWindow { directory_end } = chosen.route {
                    window.end_record = Some(directory_end);
                }
                window
            };
            let open_copy = |spool: &Arc<dyn ReadSource>| {
                let host = spool.host_window().ok_or_else(unrecognized)??;
                if matches!(chosen.route, Route::ZipWindow { .. }) {
                    open_window(
                        provider,
                        host.path,
                        host.file,
                        selected_window(host.window),
                        request,
                    )
                } else {
                    open_whole(provider, (host.path, host.file, spool.len()), None, request)
                }
            };
            let host = match source.host_window() {
                Some(host) => Some(host?),
                None => None,
            };
            match host {
                // An archive in several files inside another one finds its
                // other files there.
                _ if whole
                    && provider.adapter.reads_siblings()
                    && provider.adapter.needs_sidecars(&chosen.format)
                    && let Some(parent) = &parent =>
                {
                    let granted = budget.provider_limits(request.limits)?;
                    let meter = ReadMeter::for_listing(budget);
                    let result = provider.adapter.open_with_siblings(
                        Arc::clone(source),
                        &Siblings::new(parent, request),
                        &meter,
                        request.policy,
                        &granted,
                        budget.cancellation(),
                        request.password,
                        &request.progress,
                    );
                    charge_attempt(
                        budget,
                        &granted,
                        source.len(),
                        Some(&meter),
                        result.as_ref().ok(),
                    )?;
                    result?
                }
                // A CUE sheet or an MDS descriptor selected by itself reads
                // the files it names beside it.
                Some(host)
                    if parent.is_none()
                        && whole
                        && provider.adapter.needs_sidecars(&chosen.format)
                        && host.window.start() == 0
                        && host.window.len() == host.file.metadata()?.len() =>
                {
                    let whole_length = host.window.len();
                    held = host.slot;
                    let sidecars = sidecar_access(&host.file, selected, request)?;
                    open_whole(
                        provider,
                        (host.path, host.file, whole_length),
                        Some(&sidecars),
                        request,
                    )?
                }
                Some(host) if provider.adapter.reads_windows() => {
                    let window = host.window.narrow(chosen.offset, chosen.length)?;
                    held = host.slot;
                    open_window(
                        provider,
                        host.path,
                        host.file,
                        selected_window(window),
                        request,
                    )?
                }
                None if whole
                    && provider.adapter.reads_sets()
                    && source.in_place_set().is_some() =>
                {
                    open_set(provider, source, request)?
                }
                None if whole
                    && provider.adapter.reads_mapped()
                    && source.image_origin().is_some() =>
                {
                    let granted = budget.provider_limits(request.limits)?;
                    let meter = ReadMeter::for_listing(budget);
                    let result = provider.adapter.open_mapped(
                        Arc::clone(source),
                        &meter,
                        &granted,
                        budget.cancellation(),
                        &request.progress,
                    );
                    charge_attempt(
                        budget,
                        &granted,
                        source.len(),
                        Some(&meter),
                        result.as_ref().ok(),
                    )?;
                    result?
                }
                None if whole && provider.adapter.reads_lent() && source.lent() => {
                    open_lent(provider, source, request)?
                }
                None if source.lent() => {
                    // A provider that reads only files gets a private copy
                    // of a lent stream only within the request's own copy
                    // limit, never implicitly.
                    let spool = copy_lent(source, chosen, name, request)?;
                    uncharged = spool.1;
                    let spool = spool.0;
                    let opened = open_copy(&spool)?;
                    origin = Some(spool);
                    opened
                }
                Some(host)
                    if host.window.start() == 0
                        && whole
                        && host.window.len() == host.file.metadata()?.len() =>
                {
                    let whole_length = host.window.len();
                    held = host.slot;
                    let sidecars = match &parent {
                        None => Some(sidecar_access(&host.file, selected, request)?),
                        Some(_) => None,
                    };
                    open_whole(
                        provider,
                        (host.path, host.file, whole_length),
                        sidecars.as_ref(),
                        request,
                    )?
                }
                host => {
                    // The provider reads only whole files: copy the bytes
                    // it needs into a private file first.
                    // The copy of a split's parts takes their latest time,
                    // so its archive keeps its revision while they stay.
                    let mut mark_warning = None;
                    let mut copy = |budget: &TraversalBudget, limit| {
                        let mut writer =
                            SpoolWriter::create(budget, name, Some(chosen.length), limit)?
                                .with_progress(&request.progress);
                        if joined > 1 {
                            writer = writer.with_modified(source.joined_modified());
                        } else if let Some(host) = &host {
                            // A partition may open in place and then require a
                            // private file for its contents (such as a TAR).
                            let mark = super::super::DownloadMark::read(&host.file, &host.path)?;
                            mark_warning = keep_download_mark(mark, &writer);
                        } else if let Some(origin) = source.image_origin() {
                            mark_warning = keep_download_mark(origin.mark()?, &writer);
                        }
                        spool_window(source, chosen, budget, writer)
                    };
                    let spool = if joined > 1 && request.default_limits {
                        // Joining a split is work the user started by
                        // opening it. Like extraction, the copy is not held
                        // to an open's default size or time limit: it shows
                        // its progress, stops when cancelled, at an explicit
                        // spool limit, or while its volume keeps its
                        // free-space reserve. What it read still counts in
                        // what the open read.
                        let copying = TraversalBudget::new(
                            TraversalLimits {
                                time_limit: Duration::MAX,
                                ..TraversalLimits::default()
                            },
                            budget.cancellation(),
                        );
                        let spool = copy(&copying, request.spool_limit.unwrap_or(u64::MAX))?;
                        uncharged = copying.usage().read_bytes;
                        spool
                    } else {
                        copy(budget, request.spool_limit())?
                    };
                    let mut opened = open_copy(&spool)?;
                    opened.contents.warnings.extend(mark_warning);
                    origin = Some(spool);
                    opened
                }
            }
        }
    };
    budget.check()?;
    budget.charge_metadata(
        retained_metadata(&opened.contents).saturating_add(opened.session.map_bytes()),
    )?;
    let format = provider
        .descriptor
        .variants
        .iter()
        .find(|variant| variant.id == opened.format)
        .cloned()
        .ok_or_else(|| {
            ArchiveError::InvalidArchive(format!(
                "provider {} returned an undeclared format",
                provider.descriptor.id
            ))
        })?;
    let mut capabilities =
        ArchiveCapabilities::new(&provider.descriptor, format).with_disabled(&opened.disabled);
    let nested_copy_capabilities = (parent.is_some()
        && saveable
        && !source.lent()
        && !matches!(
            source.identity().layers.last(),
            Some(SourceLayer::Slice { .. } | SourceLayer::LogicalDisk { .. })
        )
        && capabilities.provider == "zip-rs"
        && capabilities.supports(crate::archive::ArchiveCapability::SaveCopy))
    .then(|| {
        capabilities
            .clone()
            .save_as_only("An edited child archive must be saved to a new file.".into())
    });
    let read_only = match &parent {
        Some(parent) => Some(format!(
            "This archive is inside “{}”. This kind of nested archive is read-only.",
            parent_name(parent)
        )),
        None if source.in_place_set().is_some() => Some(format!(
            "This {} archive is split into {joined} volumes. ArcForge reads a split archive but does not change it; extract its files to work with them.",
            chosen.label
        )),
        None if source.lent() => Some(format!(
            "This {} archive was read from a stream a preview host lent. It is shown read-only.",
            chosen.label
        )),
        None if through_helper => Some(format!(
            "ArcForge reads this {} through libarchive's bsdtar and does not change it; extract its files to work with them.",
            chosen.label
        )),
        None if !saveable => Some(format!(
            "This {} archive is part of a larger file, after {}. ArcForge opens it read-only, since saving it would leave out the rest of the file.",
            chosen.label,
            detection.program.unwrap_or("other content")
        )),
        None => None,
    };
    if let Some(reason) = &read_only {
        capabilities = capabilities.read_only(reason.clone());
        if source.lent() {
            capabilities = capabilities.metadata_only();
        }
    } else if joined > 1 {
        capabilities = capabilities.save_as_only(format!(
            "This {} archive is joined from {joined} parts of a split. Saving writes one file, which cannot take the place of the parts; Save As writes the archive to a new file.",
            chosen.label
        ));
    }
    validate_entry_ids(&opened.contents.entries)?;
    refuse_encrypted(&opened.contents.entries)?;
    let mut layers = match &parent {
        Some(parent) => parent
            .snapshot
            .location
            .as_ref()
            .map(|location| location.layers.clone())
            .unwrap_or_default(),
        None => Vec::new(),
    };
    let metadata_revision = match &parent {
        Some(parent) => chain_revision(parent, chosen, &opened.metadata_revision),
        None => opened.metadata_revision.clone(),
    };
    let checks_origin =
        origin.is_some() || parent.is_some() || source.in_place_set().is_some() || source.lent();
    let (path, file) = match &parent {
        Some(parent) => (
            parent.snapshot.path().to_owned(),
            parent.snapshot.location.as_ref().map_or_else(
                || parent.snapshot.source.clone(),
                |location| location.file.clone(),
            ),
        ),
        // A lent stream has no native path: its name is shown, never
        // opened again.
        None if source.lent() => (PathBuf::new(), name.to_owned()),
        None => (selected.to_owned(), selected.to_string_lossy().into_owned()),
    };
    layers.push(SourceLayerInfo {
        entry: parent.map(|parent| parent.entry),
        interpretation: chosen.clone(),
        format: opened.format.clone(),
        read_only,
        alternatives: detection.alternatives(chosen),
    });
    let location = SourceLocation { file, layers };
    let mut opened = opened;
    opened.contents.warnings.extend(warning);
    let snapshot = ArchiveSnapshot::from_parts(
        snapshot_id()?,
        path,
        metadata_revision,
        opened.contents,
        request.policy.clone(),
        capabilities,
        opened.session,
    );
    Ok(snapshot
        .with_origin(
            location,
            origin.unwrap_or_else(|| Arc::clone(source)),
            checks_origin,
            held,
            nested_copy_capabilities,
        )
        .with_uncharged_read(uncharged))
}

/// The resolver for the files the selected file needs beside it, under
/// the request's policy and budget, with the selected file's identity
/// starting every chain.
fn sidecar_access(
    file: &File,
    selected: &Path,
    request: &OpenRequest<'_>,
) -> Result<SidecarAccess, ArchiveError> {
    let policy = request
        .sidecars
        .cloned()
        .unwrap_or_else(|| SidecarPolicy::siblings_of(selected));
    Ok(SidecarAccess {
        resolver: Arc::new(SidecarResolver::new(policy)),
        budget: request.budget.clone(),
        selected: FileKey::of(file)?,
    })
}

/// Open `window` of a file with a provider that reads windows, metering
/// its reads.
fn open_window(
    provider: &RegisteredProvider,
    path: std::path::PathBuf,
    file: File,
    window: super::SourceWindow,
    request: &OpenRequest<'_>,
) -> Result<OpenedArchive, ArchiveError> {
    let budget = request.budget;
    let granted = budget.provider_limits(request.limits)?;
    let meter = ReadMeter::for_listing(budget);
    let attempt = provider.adapter.open_window(
        ProviderSource::new(path, file),
        window,
        &meter,
        request.policy,
        &granted,
        budget.cancellation(),
        request.password,
        &request.progress,
    );
    charge_attempt(
        budget,
        &granted,
        window.len(),
        Some(&meter),
        attempt.as_ref().ok(),
    )?;
    attempt
}

/// Copy the interpretation's bytes of a stream a preview host lent into a
/// private file, within the request's copy limit, for a provider that reads
/// only files. Returns the copy and the bytes it read, which its own budget
/// charged rather than the open's.
fn copy_lent(
    source: &Arc<dyn ReadSource>,
    chosen: &Interpretation,
    name: &str,
    request: &OpenRequest<'_>,
) -> Result<(Arc<dyn ReadSource>, u64), ArchiveError> {
    if request.lent_copy == 0 {
        return Err(ArchiveError::Unsupported(format!(
            "ArcForge reads {} archives from a file, not from a stream a preview host lends",
            chosen.label
        )));
    }
    if chosen.length > request.lent_copy {
        return Err(ArchiveError::LimitExceeded(format!(
            "this {} archive is {} bytes; a preview reads at most {} bytes of a {} archive the preview host lends",
            chosen.label,
            super::group_digits(chosen.length),
            super::group_digits(request.lent_copy),
            chosen.label
        )));
    }
    let copying = TraversalBudget::new(
        TraversalLimits {
            max_depth: 0,
            max_read_bytes: request.lent_copy,
            max_temp_bytes: request.lent_copy,
            time_limit: request.budget.remaining_time(),
            ..TraversalLimits::default()
        },
        request.budget.cancellation(),
    );
    let writer = SpoolWriter::create(&copying, name, Some(chosen.length), request.lent_copy)?
        .with_progress(&request.progress);
    let spool = spool_window(source, chosen, &copying, writer)?;
    Ok((spool, copying.usage().read_bytes))
}

/// Open the archive in bytes a preview host lends, read where they are.
/// The snapshot lists them; its request ends when the preview's load
/// returns, so no payload operation is offered on it.
fn open_lent(
    provider: &RegisteredProvider,
    source: &Arc<dyn ReadSource>,
    request: &OpenRequest<'_>,
) -> Result<OpenedArchive, ArchiveError> {
    let budget = request.budget;
    let granted = budget.provider_limits(request.limits)?;
    let meter = ReadMeter::default();
    let attempt = provider.adapter.open_lent(
        Arc::clone(source),
        &meter,
        request.policy,
        &granted,
        budget.cancellation(),
        request.password,
        &request.progress,
    );
    charge_attempt(
        budget,
        &granted,
        source.len(),
        Some(&meter),
        attempt.as_ref().ok(),
    )?;
    attempt
}

/// Open a set of files read where they are, such as a split ZIP's, with a
/// provider that reads sets, metering its reads.
fn open_set(
    provider: &RegisteredProvider,
    source: &Arc<dyn ReadSource>,
    request: &OpenRequest<'_>,
) -> Result<OpenedArchive, ArchiveError> {
    let budget = request.budget;
    let selected = source
        .in_place_set()
        .ok_or_else(unrecognized)?
        .selected_file()?;
    let granted = budget.provider_limits(request.limits)?;
    let meter = ReadMeter::default();
    let attempt = provider.adapter.open_set(
        ProviderSource::new(selected.path, selected.file),
        Arc::clone(source),
        &meter,
        request.policy,
        &granted,
        budget.cancellation(),
        request.password,
        &request.progress,
    );
    charge_attempt(
        budget,
        &granted,
        source.len(),
        Some(&meter),
        attempt.as_ref().ok(),
    )?;
    attempt
}

/// Open all of a file of `length` bytes with a provider, charging what the
/// attempt read whether it opens or fails. `sidecars` gives a file opened
/// on its own the files it needs beside it, such as a set's volumes.
fn open_whole(
    provider: &RegisteredProvider,
    (path, file, length): (std::path::PathBuf, File, u64),
    sidecars: Option<&SidecarAccess>,
    request: &OpenRequest<'_>,
) -> Result<OpenedArchive, ArchiveError> {
    let budget = request.budget;
    let granted = budget.provider_limits(request.limits)?;
    let mut source = ProviderSource::new(path, file);
    source.meter = ReadMeter::for_listing(budget);
    let meter = source.meter.clone();
    let attempt = provider
        .adapter
        .open_with_sidecars(
            source,
            ArchivePlacement::Whole,
            sidecars,
            request.policy,
            &granted,
            budget.cancellation(),
            request.password,
            &request.progress,
        )
        .and_then(|opened| opened.ok_or_else(unrecognized));
    charge_attempt(
        budget,
        &granted,
        length,
        provider.adapter.meters_reads().then_some(&meter),
        attempt.as_ref().ok(),
    )?;
    attempt
}

/// Charge what one provider attempt read, whether it opened or failed:
/// what it metered as it read. A provider that does not meter its reads is
/// charged what its session reports, or one pass of its file within what
/// it was allowed. A failed attempt is charged what it read and no more,
/// so a fallback to another provider, or a retry with the password the
/// first attempt asked for, still has the rest of the traversal.
fn charge_attempt(
    budget: &TraversalBudget,
    granted: &ArchiveLimits,
    length: u64,
    meter: Option<&ReadMeter>,
    opened: Option<&OpenedArchive>,
) -> Result<(), ArchiveError> {
    let one_pass = length.min(granted.max_read_bytes);
    let read = match (meter, opened) {
        (Some(meter), _) => meter.total(),
        (None, Some(opened)) => opened.session.bytes_read_opening().unwrap_or(one_pass),
        (None, None) => one_pass,
    };
    budget.charge_read(read)
}

/// Whether `provider` reads its formats through a helper program.
fn reads_through_helper(provider: &RegisteredProvider) -> bool {
    #[cfg(not(arcforge_variant = "unpacker-free"))]
    {
        provider.descriptor.id == super::super::helper::PROVIDER
    }
    #[cfg(arcforge_variant = "unpacker-free")]
    {
        let _ = provider;
        false
    }
}

/// Open a format a helper program reads (#76): the program writes the
/// archive's members as a TAR into a private copy, under the traversal's
/// time, read and temporary-disk budget, and the TAR reader opens the copy.
/// The copy keeps the source's download mark and is checked against the
/// source whenever the copy is.
#[cfg(not(arcforge_variant = "unpacker-free"))]
fn open_through_helper(
    source: &Arc<dyn ReadSource>,
    chosen: &Interpretation,
    name: &str,
    request: &OpenRequest<'_>,
) -> Result<(Arc<dyn ReadSource>, OpenedArchive), ArchiveError> {
    use super::super::helper;
    use super::super::registry::ArchiveProvider as _;
    let budget = request.budget;
    if !chosen.is_whole(source.len()) {
        return Err(ArchiveError::Unsupported(format!(
            "ArcForge reads an {} only when it is the whole file or entry",
            chosen.label
        )));
    }
    // A preview writes no private copy and runs no other program.
    if source.lent() || request.spool_limit == Some(0) {
        return Err(ArchiveError::Unsupported(format!(
            "a preview does not show an {}, which libarchive's bsdtar reads into a private copy; open it in ArcForge",
            chosen.label
        )));
    }
    let program = helper::program()?;
    let mut writer =
        SpoolWriter::create(budget, &format!("{name}.tar"), None, request.spool_limit())?
            .with_progress(&request.progress);
    let mark = match source.host_window() {
        Some(host) => {
            let host = host?;
            super::super::DownloadMark::read(&host.file, &host.path)?
        }
        None => match source.image_origin() {
            Some(origin) => origin.mark()?,
            None => None,
        },
    };
    let mark_warning = keep_download_mark(mark, &writer);
    #[cfg(windows)]
    let file = helper_input(source, name, request)?;
    let deadline = std::time::Instant::now().checked_add(budget.remaining_time());
    helper::copy_checked(
        &program,
        || {
            #[cfg(windows)]
            {
                Ok(helper::Input::<std::io::Empty>::File(file.rewound()?))
            }
            #[cfg(not(windows))]
            {
                Ok(helper::Input::Stream(SourceCursor::new(
                    Arc::clone(source),
                    budget,
                )))
            }
        },
        &mut writer,
        &helper::Limits {
            cancel: budget.cancellation(),
            deadline,
            time_limit: "traversal time",
        },
    )?;
    source.check_unchanged()?;
    let copy: Arc<dyn ReadSource> =
        Arc::new(writer.finish(source.identity().clone(), Some(Arc::clone(source)))?);
    let host = copy.host_window().ok_or_else(unrecognized)??;
    let facts = helper::LhaFacts::read(
        &mut SourceCursor::new(Arc::clone(source), budget),
        source.len(),
        usize::try_from(request.limits.max_entries).unwrap_or(usize::MAX),
        &program,
    );
    let mut descriptor = super::super::tar::TarProvider.descriptor();
    for variant in &mut descriptor.variants {
        variant.keep_compiled();
    }
    let tar = RegisteredProvider {
        descriptor,
        adapter: Box::new(super::super::tar::TarCopy {
            details: facts.details.clone(),
        }),
    };
    let mut opened = open_whole(&tar, (host.path, host.file, copy.len()), None, request)?;
    facts.describe(&mut opened.contents.entries);
    opened.contents.compressed_size = source.len();
    opened.format = chosen.format.clone();
    opened.contents.warnings.extend(mark_warning);
    Ok((copy, opened))
}

/// A private copy of the archive for the program to read as its standard
/// input, which on Windows must be a file (see [`Input`]). It counts
/// against the same temporary-disk budget and free-space reserve as the
/// TAR, and is removed when the open ends.
///
/// [`Input`]: super::super::helper::Input
#[cfg(windows)]
fn helper_input(
    source: &Arc<dyn ReadSource>,
    name: &str,
    request: &OpenRequest<'_>,
) -> Result<super::Spool, ArchiveError> {
    let mut writer = SpoolWriter::create(
        request.budget,
        name,
        Some(source.len()),
        request.spool_limit(),
    )?
    .with_progress(&request.progress);
    std::io::copy(
        &mut SourceCursor::new(Arc::clone(source), request.budget),
        &mut writer,
    )?;
    source.check_unchanged()?;
    writer.finish(source.identity().clone(), None)
}

#[cfg(arcforge_variant = "unpacker-free")]
fn open_through_helper(
    _source: &Arc<dyn ReadSource>,
    _chosen: &Interpretation,
    _name: &str,
    _request: &OpenRequest<'_>,
) -> Result<(Arc<dyn ReadSource>, OpenedArchive), ArchiveError> {
    Err(unrecognized())
}

/// Copy only the chosen range. The caller set the writer's budget, time
/// and download mark before the first byte was written.
fn spool_window(
    source: &Arc<dyn ReadSource>,
    chosen: &Interpretation,
    budget: &TraversalBudget,
    mut writer: SpoolWriter,
) -> Result<Arc<dyn ReadSource>, ArchiveError> {
    let slice: Arc<dyn ReadSource> = Arc::new(SourceSlice::new(
        Arc::clone(source),
        chosen.offset,
        chosen.length,
    )?);
    let mut cursor = SourceCursor::new(Arc::clone(&slice), budget);
    let _memory = budget.reserve_memory(super::READ_CHUNK as u64)?;
    std::io::copy(&mut cursor, &mut writer)?;
    // A file replaced while it was copied, such as a part of a split
    // renamed over, still read as it was through the handle; the copy is
    // of a file that is no longer there, so it is dropped, and removed.
    source.check_unchanged()?;
    let spool = writer.finish(slice.identity().clone(), Some(Arc::clone(source)))?;
    Ok(Arc::new(spool))
}

/// Open entry `entry` of `parent` as an archive: decode it into a private
/// copy within the request's budget and open the copy. The child is
/// read-only, keeps the entry's ID and its parent's identity in its
/// location, and fails with `SourceChanged` once the enclosing file
/// changes.
pub fn open_nested(
    registry: &ProviderRegistry,
    parent: &ArchiveSnapshot,
    entry: EntryId,
    request: &OpenRequest<'_>,
) -> Result<ArchiveSnapshot, ArchiveError> {
    open_nested_with(registry, parent, entry, request, &mut None)
}

/// An entry that did not open as an archive.
#[derive(Debug)]
pub struct NestedOpenFailure {
    pub error: ArchiveError,
    /// Why the private copy did not open, from its content, as the same
    /// bytes in a file are diagnosed (#54): set when the copy was made and
    /// its open failed for a reason other than a cancellation.
    pub diagnosis: Option<super::super::OpenDiagnosis>,
}

/// [`open_nested`], saying why a copy that was made did not open. The
/// failure is boxed: a diagnosis is large, and a failure is rare.
pub fn open_nested_diagnosed(
    registry: &ProviderRegistry,
    parent: &ArchiveSnapshot,
    entry: EntryId,
    request: &OpenRequest<'_>,
) -> Result<ArchiveSnapshot, Box<NestedOpenFailure>> {
    let mut diagnosis = None;
    open_nested_with(registry, parent, entry, request, &mut diagnosis)
        .map_err(|error| Box::new(NestedOpenFailure { error, diagnosis }))
}

fn open_nested_with(
    registry: &ProviderRegistry,
    parent: &ArchiveSnapshot,
    entry: EntryId,
    request: &OpenRequest<'_>,
    diagnosis: &mut Option<super::super::OpenDiagnosis>,
) -> Result<ArchiveSnapshot, ArchiveError> {
    let budget = request.budget;
    budget.check()?;
    let before = budget.usage().read_bytes;
    let depth = parent
        .location
        .as_ref()
        .map_or(1, |location| location.layers.len());
    if depth > budget.limits().max_depth as usize {
        return Err(ArchiveError::LimitExceeded(format!(
            "archives nested more than {} deep",
            budget.limits().max_depth
        )));
    }
    parent.check_backing()?;
    let (child_source, warning) = entry_source(parent, entry, request)?;
    let record = parent
        .entry(entry)
        .ok_or(ArchiveError::EntryNotFound(entry))?;
    let name = record.name.display.clone();
    let layer = LayerEntry {
        entry_id: entry,
        name: name.clone(),
        parent_snapshot: parent.id.clone(),
        parent_revision: parent.metadata_revision.clone(),
        parent_provider: parent.capabilities().provider.clone(),
        encrypted: record.encrypted || parent.names_encrypted(),
    };
    let opened = open_detected(
        registry,
        Arc::clone(&child_source),
        &name,
        parent.path(),
        Some(Parent {
            snapshot: parent,
            entry: layer,
        }),
        request,
    );
    let mut child = match opened {
        Ok(child) => child,
        Err(error) => {
            // Classify the child while its bytes are still available.
            if !matches!(error, ArchiveError::Cancelled) {
                *diagnosis = Some(super::super::diagnose_source(child_source.as_ref(), &error));
            }
            return Err(error);
        }
    };
    drop(child_source);
    if let Some(warning) = warning {
        child.warnings.push(warning);
    }
    // The child's open read the parent's open, the copy and its own open.
    let read = budget.usage().read_bytes.saturating_sub(before);
    Ok(child.with_opened_read(enclosing_read(parent).saturating_add(read)))
}

/// The bytes of a file in `parent`: where they are when the parent has them
/// in one piece, or else in a private copy. The text is a warning about that
/// copy.
fn entry_source(
    parent: &ArchiveSnapshot,
    entry: EntryId,
    request: &OpenRequest<'_>,
) -> Result<(Arc<dyn ReadSource>, Option<String>), ArchiveError> {
    let budget = request.budget;
    let record = parent
        .entry(entry)
        .ok_or(ArchiveError::EntryNotFound(entry))?;
    if record.kind != EntryKind::File {
        return Err(ArchiveError::Unsupported(format!(
            "entry {entry} is not a file, so it cannot be opened as an archive"
        )));
    }
    parent.check_entry(super::super::EntryAccess::Extract, entry)?;
    let name = record.name.display.clone();
    // The child must notice a change to the file it came from. A parent
    // opened from a private copy or a window already knows its source; one
    // opened directly by its provider, or the copy a save wrote, gets the
    // file opened now, before the provider reads the entry from it. The
    // provider's own check that its file is unchanged then ties the two
    // together, and the check after the copy covers the time between.
    let backing: Arc<dyn ReadSource> = match &parent.origin {
        Some(origin) => Arc::clone(&origin.source),
        None => Arc::new(HostFile::open_selected(parent.path())?),
    };
    let base = backing.identity().clone();
    let identity = base.with(SourceLayer::Entry {
        snapshot: parent.id.clone(),
        metadata_revision: parent.metadata_revision.clone(),
        entry_id: entry,
        name: name.clone(),
        provider: parent.capabilities().provider.clone(),
        format: parent.capabilities().format.id.clone(),
    });
    if let Some(mapped) = parent
        .session
        .mapped_entry(entry, &backing, &identity, request)?
    {
        if record.container.size != Some(mapped.len()) || mapped.image_origin().is_none() {
            return Err(ArchiveError::InvalidArchive(
                "invalid logical disk source".into(),
            ));
        }
        mapped.check_unchanged()?;
        Ok((mapped, None))
    } else if let Some(window) = parent.session.entry_window(entry)? {
        // Only a checked, direct extent qualifies. The provider reads it
        // through a bounded window, or the usual copy step in
        // open_interpretation supplies a file containing just these bytes.
        if record.container.size != Some(window.len()) || window.len() >= backing.len() {
            return Err(ArchiveError::InvalidArchive(
                "invalid nested source window".into(),
            ));
        }
        let mut slice = SourceSlice::new(backing, window.start(), window.len())?;
        slice.identity = identity.with(SourceLayer::Slice {
            offset: window.start(),
            length: window.len(),
        });
        slice.check_unchanged()?;
        Ok((Arc::new(slice), None))
    } else {
        // Determine available temporary space before the reservation. The
        // stream's output limit includes the space reserved for this copy.
        let limit = request.spool_limit();
        let expected = record.container.size;
        let _workspace = budget.reserve_memory(parent.session.copy_workspace(entry)?)?;
        let mut writer = SpoolWriter::create(budget, &name, expected, limit)?;
        // The parent's decoders copy the entry, with the memory the request
        // gives them; the child's own open below takes `request.limits`.
        let copy_memory = request.copy_memory.unwrap_or(request.limits.decoder_memory);
        let limits = budget.stream_limits(limit, copy_memory);
        let mut stream = super::super::begin_stream(parent, &limits, budget.cancellation())?;
        let warning = keep_download_mark(stream.download_mark().ok().flatten(), &writer);
        // The stream reports the bytes written of the declared size, and apart
        // from them what it decodes only to reach the entry: the members before
        // it in a solid block or a compressed TAR, which can take far longer
        // than the copy itself.
        let mut copying = |at: StreamProgress| {
            request.progress.report(
                OpenProgress::bytes(OpenPhase::Copying, at.entry_bytes_written, expected)
                    .decoded(at.bytes_discarded, None),
            );
        };
        let copied = stream
            .preflight_entries(&mut std::iter::once(entry))
            .and_then(|()| stream.copy_entry(entry, &mut writer, &mut copying));
        // What the stream read, and decoded only to reach the entry, counts
        // whether or not the copy and the stream's last check succeed.
        let used = stream.totals();
        let finished = match copied {
            Ok(_) => stream.finish(),
            Err(error) => Err(error),
        };
        let read = finished
            .as_ref()
            .map_or(used.bytes_read, |totals| totals.bytes_read);
        budget.charge_read(read)?;
        budget.charge_decoded(used.bytes_discarded)?;
        finished?;
        backing.check_unchanged()?;
        let spool = writer.finish(identity, Some(backing))?;
        // Cycle protection: an entry whose bytes are an archive it is inside
        // would open inside itself forever.
        if base.repeats_copy(spool.len(), spool.crc32()) {
            return Err(ArchiveError::InvalidArchive(format!(
                "“{name}” holds the same bytes as an archive it is inside, so opening it would repeat that archive without end"
            )));
        }
        Ok((Arc::new(spool), warning))
    }
}

/// The files beside an archive that is inside another one: the other files
/// of the parent, by their paths from the folder of the archive (#1016).
pub struct Siblings<'a> {
    parent: &'a ArchiveSnapshot,
    entry: EntryId,
    request: &'a OpenRequest<'a>,
    /// By the path in lowercase. Windows, where such sets come from, does
    /// not tell the case apart.
    files: std::collections::HashMap<String, EntryId>,
}

impl<'a> Siblings<'a> {
    fn new(parent: &Parent<'a>, request: &'a OpenRequest<'a>) -> Self {
        let archive = &parent.entry.name;
        let folder = archive.rfind('/').map_or("", |at| &archive[..=at]);
        let mut files = std::collections::HashMap::new();
        for file in &parent.snapshot.entries {
            if file.id != parent.entry.entry_id
                && file.kind == EntryKind::File
                && let Some(path) = file.name.display.strip_prefix(folder)
            {
                files.entry(path.to_ascii_lowercase()).or_insert(file.id);
            }
        }
        Self {
            parent: parent.snapshot,
            entry: parent.entry.entry_id,
            request,
            files,
        }
    }

    /// The name of the archive, without its folder.
    pub fn name(&self) -> &str {
        let path = self
            .parent
            .entry(self.entry)
            .map_or("", |entry| entry.name.display.as_str());
        path.rsplit('/').next().unwrap_or(path)
    }

    /// The paths of the files, in lowercase.
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.files.keys().map(String::as_str)
    }

    /// The bytes of the file at `path`, whatever its case. `None` when there
    /// is no such file.
    pub fn open(&self, path: &str) -> Result<Option<Arc<dyn ReadSource>>, ArchiveError> {
        let Some(&entry) = self.files.get(&path.to_ascii_lowercase()) else {
            return Ok(None);
        };
        self.request.budget.check()?;
        entry_source(self.parent, entry, self.request).map(|(source, _)| Some(source))
    }
}

/// What opening `parent` read. A provider that does not count it is taken
/// to have read its file once.
fn enclosing_read(parent: &ArchiveSnapshot) -> u64 {
    parent
        .bytes_read_opening()
        .unwrap_or_else(|| std::fs::metadata(parent.path()).map_or(0, |metadata| metadata.len()))
}

/// Give the private copy the enclosing file's "downloaded from the
/// internet" mark, so files extracted from the child carry it too. A
/// warning when it cannot be kept.
fn keep_download_mark(
    mark: Option<super::super::DownloadMark>,
    writer: &SpoolWriter,
) -> Option<String> {
    let mark = mark?;
    let kept = writer.mark(&mark).unwrap_or(false);
    (!kept).then(|| {
        "The download mark of the enclosing file could not be kept on the private copy; files extracted from this archive will not carry it.".to_owned()
    })
}

fn parent_name(parent: &Parent<'_>) -> String {
    parent
        .snapshot
        .location
        .as_ref()
        .map(|location| location.nesting_path(" › "))
        .unwrap_or_else(|| file_name(parent.snapshot.path()))
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The revision of a nested layer binds its parent's revision, the entry
/// and how it was read, so a change anywhere above makes it differ.
fn chain_revision(parent: &Parent<'_>, chosen: &Interpretation, own: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(b"arcforge-nested-revision-v1\0");
    hash.update(parent.snapshot.metadata_revision.as_bytes());
    hash.update(b"\0");
    hash.update(parent.entry.entry_id.to_le_bytes());
    for part in [&chosen.id, &chosen.provider, own] {
        hash.update(part.as_bytes());
        hash.update(b"\0");
    }
    super::hex(&hash.finalize())
}

/// The raw metadata a layer retains, from its hex-encoded fields.
fn retained_metadata(contents: &ArchiveContents) -> u64 {
    let mut total = contents.comment_hex.len() as u64 / 2;
    for entry in &contents.entries {
        let hex = entry.raw_name_hex.len()
            + entry.raw_extra_hex.len()
            + entry.raw_comment_hex.len()
            + entry.raw_local_name_hex.len()
            + entry.raw_local_extra_hex.len();
        total = total.saturating_add(hex as u64 / 2);
    }
    total
}
