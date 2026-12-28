//! Opening a source through detection, and an entry of an open archive as
//! an archive of its own (#53).
//!
//! Each open uses the caller's [`TraversalBudget`]. Nested opens read a
//! validated partition in place when possible, or decode the selected
//! entry into a [`Spool`]. They never unpack the entire parent archive.
//! A layer inside another archive, or after a program, is read-only:
//! saving it back through the enclosing archive is #54.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::super::diagnosis::program_kind;
use super::super::registry::{
    ArchiveContents, ArchivePlacement, OpenedArchive, ProviderRegistry, ProviderSource,
    RegisteredProvider, refuse_encrypted, snapshot_id, unrecognized, validate_entry_ids,
};
use super::super::source_files::SourceFiles;
use super::super::stream::{STREAM_PROVIDER, StreamFailure, StreamFormat};
use super::super::temporary::TemporaryCopy;
#[cfg(not(arcforge_variant = "unpacker-free"))]
use super::super::views;
use super::super::{
    ArchiveCapabilities, ArchiveError, ArchiveLimits, ArchivePassword, ArchiveSnapshot,
    DecoderMemory, EntryId, EntryKind, EntryVerdict, FilenamePolicy, IntegrityMode, OpenPhase,
    OpenProgress, OpenProgressSink, StreamLimits, StreamProgress, TestProgress, TestReport,
    TestedEntry, UnsupportedLayout, tar, test_archive,
};
use super::detect::{CABINET, Confidence, Route};
use tar::volumes::Ending;

use super::{
    Detection, FileKey, FileState, HostFile, Interpretation, ReadMeter, ReadSource, SidecarAccess,
    SidecarPolicy, SidecarResolver, SourceCursor, SourceIdentity, SourceLayer, SourceSlice,
    SpoolWriter, TraversalBudget, TraversalLimits, detect,
};

use crate::level::{self, Level};
use crate::{BuildVariant, EditionFeature};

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
    /// A copy of the entry that [`open_nested`] opens, made before for
    /// another program: the private copy is written from it, and the entry
    /// is not decoded again. A copy of another entry or another revision is
    /// not used.
    pub copied: Option<&'a TemporaryCopy>,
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
    /// Read numbered parts where they are, without a private copy of them
    /// joined. ArcForge just wrote them, so no other reading of the selected
    /// file is looked for.
    pub(in crate::archive) in_place: bool,
    /// The file when an earlier look at it began, for an open that follows it. A file
    /// that is another one since is refused with [`ArchiveError::SourceChanged`].
    pub since: Option<FileState>,
    /// What the app has for the user (#1161). A file above it is refused with
    /// [`ArchiveError::NeedsLevel`] once its format is known. Everything opens
    /// unless the app says otherwise.
    pub level: Level,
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
            copied: None,
            progress: OpenProgressSink::default(),
            sidecars: None,
            default_limits: false,
            lent_copy: 0,
            in_place: false,
            since: None,
            level: Level::Ultimate,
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
    /// How many files, this one included, have names like the parts of one
    /// file, when this one is an archive by itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub neighbors: Option<usize>,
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

    /// The other ways to read this archive that `level` has.
    pub fn alternatives(&self, level: Level) -> Vec<&Interpretation> {
        let Some((current, outer)) = self.layers.split_last() else {
            return Vec::new();
        };
        let name = current
            .entry
            .as_ref()
            .map_or(&self.file, |entry| &entry.name);
        let items = std::iter::once(&current.interpretation)
            .chain(&current.alternatives)
            .collect();
        let within = Within::new(level, items, name, Some((&self.file, outer)));
        let others = current.alternatives.iter();
        others.filter(|item| within.has(item)).collect()
    }
}

/// Open the file the user selected, through detection, under the
/// request's budget.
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
    let metadata = match std::fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if request.since.is_some() => return Err(super::look_failed(path, true, error)),
        Err(error) => return Err(error.into()),
    };
    let state = FileState::new(path, &metadata);
    if let Some(since) = &request.since
        && (!metadata.is_file() || since != &state)
    {
        return Err(ArchiveError::SourceChanged);
    }
    if !metadata.is_file() {
        return Err(ArchiveError::Unsupported(
            "source is not a regular file".into(),
        ));
    }
    let budget = request.budget.for_open();
    let request = &OpenRequest {
        budget: &budget,
        ..request.clone()
    };
    // The snapshot counts everything the open read: detection, a private
    // copy and, for a split, the readings tried.
    let before = request.budget.usage().read_bytes;
    // A file named as a numbered part of a byte split may be one, or a file
    // of its own that happens to have such a name.
    let snapshot = match super::SplitName::of(path) {
        Some(split) => open_named_part(registry, path, &split, request),
        None => open_file(registry, path, request),
    }
    .and_then(|snapshot| {
        // A list of what is left of a cut file can look like the whole one.
        state.check()?;
        request.budget.check_beside()?;
        Ok(snapshot)
    })
    .map_err(|error| request.budget.or_changed(state.or_changed(error)))?;
    let read = request.budget.usage().read_bytes.saturating_sub(before);
    let mut snapshot = snapshot.with_opened_read(read);
    snapshot.folder_refused = request.budget.folder_refused();
    Ok(snapshot)
}

#[cfg(test)]
type OpenHook = Box<dyn FnMut(&Path)>;

#[cfg(test)]
thread_local! {
    static TEST_OPEN: std::cell::RefCell<Option<OpenHook>> =
        const { std::cell::RefCell::new(None) };
}

/// Run the hook of this thread for the file just opened at `path`. It is
/// taken out while it runs, so an open it starts runs without it.
#[cfg(test)]
pub(super) fn opened_host_file(path: &Path) {
    let Some(mut hook) = TEST_OPEN.with(|cell| cell.borrow_mut().take()) else {
        return;
    };
    hook(path);
    TEST_OPEN.with(|cell| {
        let mut cell = cell.borrow_mut();
        if cell.is_none() {
            *cell = Some(hook);
        }
    });
}

/// Removes the hook of this thread when dropped.
#[cfg(test)]
#[must_use]
pub(in crate::archive) struct OpenHookGuard(());

#[cfg(test)]
impl Drop for OpenHookGuard {
    fn drop(&mut self) {
        TEST_OPEN.with(|cell| *cell.borrow_mut() = None);
    }
}

/// Run `hook` with the path of each host file opened on this thread, after
/// its stamp is taken, until the guard is dropped.
#[cfg(test)]
pub(in crate::archive) fn on_open_for_tests(hook: impl FnMut(&Path) + 'static) -> OpenHookGuard {
    TEST_OPEN.with(|cell| *cell.borrow_mut() = Some(Box::new(hook)));
    OpenHookGuard(())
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
    // The only part of a split is the whole archive, and a format without a
    // signature is known by the name before the part's number.
    let name = file_name(&super::split::joined_name(&path));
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
    } else if tar::volumes::is_later_volume(&*source)?
        && let Some(set) = tar_volumes(&path, &source, Ending::Unknown, request)?
    {
        open_tar_volumes(registry, set, &name, &path, request)
    } else {
        let alone = open_detected(registry, Arc::clone(&source), &name, &path, None, request);
        match other_volumes(&path, &source, &alone, request)? {
            Some(set) => open_tar_volumes(registry, set, &name, &path, request),
            None => alone,
        }
    };
    match opened {
        Err(ArchiveError::UnsupportedLayout(UnsupportedLayout::SplitZip)) => {
            open_split_zip(registry, &path, request)
        }
        opened => opened,
    }
}

/// The volumes that go with the selected file, which `alone` is without them: a
/// TAR that lacks its end, or that can be the last volume, or no archive.
fn other_volumes(
    path: &Path,
    source: &Arc<dyn ReadSource>,
    alone: &Result<ArchiveSnapshot, ArchiveError>,
    request: &OpenRequest<'_>,
) -> Result<Option<tar::volumes::VolumeSet>, ArchiveError> {
    let ending = match alone {
        Ok(snapshot) if snapshot.capabilities.provider != tar::TAR_PROVIDER => return Ok(None),
        Ok(snapshot) if snapshot.session.unlisted_part().is_none() => Ending::There,
        Ok(_) => Ending::Missing,
        Err(ArchiveError::Cancelled) => return Ok(None),
        Err(_) => Ending::Unknown,
    };
    tar_volumes(path, source, ending, request)
}

/// The volumes of the TAR that the selected file is one of (#1113), unless the
/// request says how to read the file itself.
fn tar_volumes(
    path: &Path,
    source: &Arc<dyn ReadSource>,
    ending: Ending,
    request: &OpenRequest<'_>,
) -> Result<Option<tar::volumes::VolumeSet>, ArchiveError> {
    if request.open_as.is_some() || !BuildVariant::CURRENT.has(EditionFeature::EveryFormat) {
        return Ok(None);
    }
    tar::volumes::open_set(path, &**source, ending, request.sidecars, request.budget)
}

/// Open the volumes `set` as the one archive that they are.
fn open_tar_volumes(
    registry: &ProviderRegistry,
    set: tar::volumes::VolumeSet,
    name: &str,
    path: &Path,
    request: &OpenRequest<'_>,
) -> Result<ArchiveSnapshot, ArchiveError> {
    let source: Arc<dyn ReadSource> = Arc::new(set.source);
    let mut snapshot = open_detected(registry, source, name, path, None, request)?;
    if let Some(layer) = snapshot
        .location
        .as_mut()
        .and_then(|location| location.layers.last_mut())
    {
        layer.interpretation.evidence = format!(
            "The first of {} volumes that `tar --multi-volume` wrote. They are read as one archive.",
            set.volumes
        );
    }
    snapshot.volumes = u32::try_from(set.volumes).ok();
    if let Some(volume) = &set.by_name {
        snapshot.add_caution(format!(
            "Nothing in the volume “{}” says that it belongs to this archive. It is read as the next one because of its name.",
            volume.to_string_lossy()
        ));
    }
    Ok(snapshot)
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
    // It is read where it is in every case, not only when it is new.
    let mut request = request.clone();
    request.in_place = false;
    let snapshot = open_detected(registry, source, &name, path, None, &request)?;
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

/// Open a file named as part `split.index` of a split: alone, or its parts
/// joined, unless the request chooses one. The way not taken is offered for
/// Open As when it exists.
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
        let (joined, neighbors) = look_for_parts(path, split, request);
        request.budget.forget_beside(neighbors);
        let offered = match joined {
            Ok(joined) => (joined.joined_parts() > 1).then(|| split_interpretation(&joined)),
            Err(ArchiveError::Cancelled) => return Err(ArchiveError::Cancelled),
            Err(_) => None,
        };
        return Ok(offer(snapshot, offered));
    }
    if request.in_place {
        let joined = super::split::open_split(path, split, request.sidecars, request.budget)?;
        if joined.joined_parts() < 2 {
            return open_file(registry, path, request);
        }
        let inner = chosen.flatten().flatten();
        return open_joined(
            registry,
            joined.read_in_place(),
            split,
            path,
            inner,
            request,
        );
    }
    let Some(Some(inner)) = chosen else {
        let (joined, neighbors) = look_for_parts(path, split, request);
        let snapshot = open_part_or_file(registry, path, split, joined, request)?;
        let layers = snapshot.location.as_ref().map(|location| &location.layers);
        let is_joined = layers
            .and_then(|layers| layers.last())
            .is_some_and(|layer| layer.interpretation.id.starts_with(SPLIT_PREFIX));
        if !is_joined {
            request.budget.forget_beside(neighbors);
        }
        return Ok(snapshot);
    };
    let joined = super::split::open_split(path, split, request.sidecars, request.budget)?;
    let snapshot = open_joined(registry, joined, split, path, inner, request)?;
    let alone = file_interpretations(registry, path, request)?;
    Ok(alone
        .into_iter()
        .fold(snapshot, |snapshot, choice| offer(snapshot, Some(choice))))
}

/// Find the files whose names belong to one set with `path`. The result has their
/// places among the files that the budget remembers. They may change when the file
/// opens alone.
fn look_for_parts(
    path: &Path,
    split: &super::SplitName,
    request: &OpenRequest<'_>,
) -> (
    Result<super::JoinedSource, ArchiveError>,
    std::ops::Range<usize>,
) {
    let first = request.budget.count_beside();
    let joined = super::split::open_split(path, split, request.sidecars, request.budget);
    (joined, first..request.budget.count_beside())
}

/// Open a file whose name is one of a set. Archives of one day each and the
/// disks of a set have such names, too, so a complete archive opens alone, and
/// Info says that there are others. The parts are joined for a file that is no
/// archive by itself, or ends too early.
fn open_part_or_file(
    registry: &ProviderRegistry,
    path: &Path,
    split: &super::SplitName,
    joined: Result<super::JoinedSource, ArchiveError>,
    request: &OpenRequest<'_>,
) -> Result<ArchiveSnapshot, ArchiveError> {
    let joined = match joined {
        Err(ArchiveError::Cancelled) => return Err(ArchiveError::Cancelled),
        joined => joined,
    };
    // The header of an archive can say that it goes on behind the last part.
    // Only a number says that the file is one.
    let missing_end = match &joined {
        Ok(joined) if !split.is_vague() => joined.missing_end()?,
        _ => None,
    };
    if joined
        .as_ref()
        .is_ok_and(|joined| joined.joined_parts() < 2)
    {
        return match missing_end {
            Some(missing) => Err(missing),
            None => open_file(registry, path, request),
        };
    }
    // The limits of an open are for the archive, and not for the looks at the
    // files that show where it is.
    let aside = |path: &Path| {
        let budget = request.default_limits.then(|| {
            let limits = request.budget.limits().clone();
            TraversalBudget::new(limits, request.budget.cancellation()).for_open()
        });
        let mut request = request.clone();
        request.budget = budget.as_ref().unwrap_or(request.budget);
        let opened = open_file(registry, path, &request);
        // The files that this one needs are not among those of the open then.
        match &budget {
            Some(budget) => opened
                .and_then(|snapshot| budget.check_beside().map(|()| snapshot))
                .map_err(|error| budget.or_changed(error)),
            None => opened,
        }
    };
    let alone = match aside(path) {
        // A limit of the open does not hold the copy of joined parts.
        Err(ArchiveError::LimitExceeded(_)) if joined.is_ok() => None,
        Err(ArchiveError::Cancelled) => return Err(ArchiveError::Cancelled),
        Err(error) if !not_an_archive(&error) && !looks_like_a_split_zip(&error) => {
            return Err(missing_end.unwrap_or(error));
        }
        alone => Some(alone),
    };
    let joined = match joined {
        Ok(joined) => joined,
        Err(error) => return without_a_part(alone, error, path, split, request),
    };
    let part = Part::of(&joined, split);
    let end = match &alone {
        Some(Ok(alone)) => match part.end(alone, &joined, request)? {
            End::Here if part.can_be_a_rest(alone, &joined)? => End::Further,
            end => end,
        },
        _ => End::Further,
    };
    let (offered, count) = (split_interpretation(&joined), joined.joined_parts());
    // Behind a complete archive no file is a part of it.
    let is_apart = end == End::Here
        || match &alone {
            Some(alone) if part.index > 0 => {
                part.follows_a_whole_file(&aside, alone.is_ok(), &joined, request)?
            }
            _ => false,
        };
    let alone = match alone {
        Some(alone) if is_apart => {
            return alone.map(|alone| offer(beside_others(alone, count), Some(offered)));
        }
        alone => alone,
    };
    if let Some(missing) = missing_end {
        return Err(missing);
    }
    let mut lengths = joined.parts().files().into_iter().map(|file| file.len());
    let length = lengths.next();
    let is_even = lengths.all(|other| Some(other) == length);
    match open_joined(registry, joined, split, path, None, request) {
        Ok(mut snapshot) => {
            if let Some(Ok(alone)) = alone
                && !part.belongs(&alone, &snapshot)
            {
                return Ok(offer(beside_others(alone, count), Some(offered)));
            }
            // The last part is shorter than the others in nearly every set.
            if is_even && !shows_its_end(&snapshot) {
                snapshot.warnings.push(format!(
                    "All {count} parts have the same length, so parts can be missing at the end. The archive does not say where it ends."
                ));
            }
            if end == End::Unknown {
                snapshot.warnings.push(
                    "ArcForge joined this file with the ones behind it, because only reading all of it shows where it ends. Open As shows it alone."
                        .into(),
                );
            }
            let choices = file_interpretations(registry, path, request)?;
            Ok(choices
                .into_iter()
                .fold(snapshot, |snapshot, choice| offer(snapshot, Some(choice))))
        }
        Err(error) if not_an_archive(&error) => match alone {
            Some(Ok(alone)) => Ok(offer(alone, Some(offered))),
            Some(Err(alone)) if split.is_vague() => Err(alone),
            _ => Err(error),
        },
        Err(error) => Err(error),
    }
}

/// What a file is whose set cannot be joined, for `error`. A name with a number
/// says that it is a part, and the names of `split` say so only beside a file
/// that starts an archive.
fn without_a_part(
    alone: Option<Result<ArchiveSnapshot, ArchiveError>>,
    error: ArchiveError,
    path: &Path,
    split: &super::SplitName,
    request: &OpenRequest<'_>,
) -> Result<ArchiveSnapshot, ArchiveError> {
    let is_about_parts = matches!(
        error,
        ArchiveError::MissingSidecar { .. }
            | ArchiveError::SidecarDenied { .. }
            | ArchiveError::InvalidArchive(_)
    );
    match alone {
        Some(alone) if split.is_vague() => {
            let mut alone = alone?;
            // A compressed file does not say where it ends. Files of one day each
            // start alike.
            let is_first = split.index == 1
                && alone.capabilities().provider == STREAM_PROVIDER
                && stream_of(path) != stream_of(&path.with_file_name(split.part(2)));
            if is_first || !lists_all(&alone) {
                alone.warnings.extend(super::split::missing_part(path));
            }
            Ok(alone)
        }
        Some(Ok(mut alone)) if is_about_parts => {
            if !matches!(error, ArchiveError::MissingSidecar { .. }) || ends_in_the_file(&alone) {
                return Ok(alone);
            }
            // The first part of a compressed file opens up to where the missing
            // part starts. A whole one only has such a name.
            match is_whole_stream(&alone, split, request)? {
                Some(true) => {}
                Some(false) => return Err(error),
                None => alone.warnings.push(format!(
                    "{error}. Only reading all of this file shows whether it goes on there."
                )),
            }
            Ok(alone)
        }
        _ => Err(error),
    }
}

/// Whether an archive that opened from joined parts has its end in them, as far
/// as opening it shows.
fn shows_its_end(joined: &ArchiveSnapshot) -> bool {
    let cautions = joined.session.cautions();
    let is_open = joined.capabilities().provider == STREAM_PROVIDER && !Part::has_index(joined);
    lists_all(joined) && !is_open && !cautions.iter().any(|caution| caution == tar::NO_END_MARKER)
}

/// The bytes of a part can start as a split ZIP does. Its files have other
/// names.
fn looks_like_a_split_zip(error: &ArchiveError) -> bool {
    matches!(
        error,
        ArchiveError::UnsupportedLayout(UnsupportedLayout::SplitZip)
    )
}

/// The format of the compressed file at `path`.
fn stream_of(path: &Path) -> Option<StreamFormat> {
    let mut head = Vec::new();
    let file = super::open_for_reading(path, true).ok()?;
    file.take(super::detect::PROBE_BYTES as u64)
        .read_to_end(&mut head)
        .ok()?;
    StreamFormat::detect("", &head)
}

/// Where an archive ends that starts in a file of a set.
#[derive(Clone, Copy, PartialEq)]
enum End {
    /// In the file.
    Here,
    /// In a file behind it.
    Further,
    /// Only reading all of it can tell.
    Unknown,
}

/// The selected file among the files of its set.
#[derive(Clone, Copy)]
struct Part {
    /// Its place, from 0.
    index: usize,
    /// Where it starts in the joined file, and its length.
    start: u64,
    length: u64,
}

impl Part {
    /// The most that is read or decoded to find an end.
    const LOOKED_AT: u64 = 64 << 20;
    const DECODED: u64 = 1 << 30;
    /// Readers of archives that have their list or a mark at the end.
    const WITH_END: [&'static str; 4] = ["zip-rs", "sevenz-rust2", "tar-rs", "rars"];

    fn of(joined: &super::JoinedSource, split: &super::SplitName) -> Self {
        Self::at(
            joined,
            usize::try_from(split.index - 1).unwrap_or(usize::MAX),
        )
    }

    fn at(joined: &super::JoinedSource, index: usize) -> Self {
        let files = joined.parts().files();
        let length = |file: &Arc<super::PartFile>| file.len();
        Self {
            index,
            start: files.iter().take(index).map(length).sum(),
            length: files.get(index).map_or(0, length),
        }
    }

    /// Whether the file is a program with other data behind it.
    #[cfg(not(arcforge_variant = "unpacker-free"))]
    fn has_data_behind(alone: &ArchiveSnapshot) -> bool {
        alone.capabilities().provider == views::PROVIDER
            && alone
                .entries
                .iter()
                .any(|entry| entry.name.display == views::OVERLAY)
    }

    // Unpacker Free has no program resource view to mistake for an installer.
    #[cfg(arcforge_variant = "unpacker-free")]
    fn has_data_behind(_: &ArchiveSnapshot) -> bool {
        false
    }

    /// The first bytes from `at` on.
    fn start(joined: &super::JoinedSource, at: u64) -> Result<Vec<u8>, ArchiveError> {
        let mut head = vec![0; super::detect::PROBE_BYTES];
        let mut filled = 0;
        while filled < head.len() {
            match joined.read_at(at + filled as u64, &mut head[filled..])? {
                0 => break,
                count => filled += count,
            }
        }
        head.truncate(filled);
        Ok(head)
    }

    /// The format of the compressed file that starts at `at`.
    fn stream(joined: &super::JoinedSource, at: u64) -> Result<Option<StreamFormat>, ArchiveError> {
        Ok(StreamFormat::detect("", &Self::start(joined, at)?))
    }

    /// Where the archive ends that this file opens as.
    fn end(
        self,
        alone: &ArchiveSnapshot,
        joined: &super::JoinedSource,
        request: &OpenRequest<'_>,
    ) -> Result<End, ArchiveError> {
        if !lists_all(alone) {
            return Ok(End::Further);
        }
        match alone.capabilities().provider.as_str() {
            STREAM_PROVIDER => return self.end_of_stream(alone, joined, request),
            provider if Self::WITH_END.contains(&provider) => return Ok(End::Here),
            _ => {}
        }
        // An installer has its files behind the program, and the rest of them can
        // be in the next file. That one can be a program of its own.
        if Self::has_data_behind(alone) {
            let next = Self::start(joined, self.start + self.length)?;
            return Ok(if program_kind(&next).is_some() {
                End::Here
            } else {
                End::Further
            });
        }
        let end = alone
            .entries
            .iter()
            .map(|entry| {
                entry
                    .local_header_offset
                    .saturating_add(entry.compressed_size)
            })
            .max();
        if end > Some(self.length) {
            return Ok(End::Further);
        }
        // The first part of an archive can open as well when the list is at its
        // start, so the entry whose data is stored last is read.
        let files = alone.entries.iter();
        let last = files
            .filter(|entry| entry.kind == EntryKind::File && !entry.encrypted)
            .max_by_key(|entry| entry.local_header_offset);
        let Some(last) = last.filter(|last| last.size <= Self::LOOKED_AT) else {
            return Ok(End::Here);
        };
        // The place of a partition was compared with the end of the file.
        if alone.session.entry_window(last.id)?.is_some() {
            return Ok(End::Here);
        }
        Ok(match Self::test(alone, last.id, request)? {
            Some(report) => {
                let damaged =
                    |entry: &TestedEntry| matches!(entry.verdict, EntryVerdict::Damaged { .. });
                if report.archive_damage.is_some() || report.entries.iter().any(damaged) {
                    End::Further
                } else {
                    End::Here
                }
            }
            None => End::Here,
        })
    }

    /// A compressed file has no list, and few formats have a size at their end.
    fn end_of_stream(
        self,
        alone: &ArchiveSnapshot,
        joined: &super::JoinedSource,
        request: &OpenRequest<'_>,
    ) -> Result<End, ArchiveError> {
        let format = Self::stream(joined, self.start)?;
        // A part has the start of a compressed file only at the start of its
        // set. So the next file with one is a file of its own as well.
        if self.index > 0 || format.is_some() && Self::stream(joined, self.length)? == format {
            return Ok(End::Here);
        }
        if Self::has_index(alone) {
            return Ok(End::Here);
        }
        let entry = alone.entries.first();
        let Some(entry) = entry.filter(|_| self.length <= Self::LOOKED_AT) else {
            return Ok(End::Unknown);
        };
        let Some(report) = Self::test(alone, entry.id, request)? else {
            return Ok(End::Unknown);
        };
        // A file that is damaged and has its end is a file of its own. Other
        // data behind one is a sign that it goes on.
        let early = StreamFailure::Truncated.to_string();
        let ends_early = report.entries.iter().any(|entry| {
            matches!(&entry.verdict, EntryVerdict::Damaged { reason } if reason.contains(&early))
        });
        Ok(if ends_early || alone.session.unlisted_part().is_some() {
            End::Further
        } else {
            End::Here
        })
    }

    /// Whether the index at the end of a compressed file leads to its start. Its
    /// size is known then.
    fn has_index(alone: &ArchiveSnapshot) -> bool {
        let format = &alone.capabilities().format.id;
        let entry = alone.entries.first();
        [StreamFormat::Xz, StreamFormat::Lzip]
            .iter()
            .any(|indexed| format == indexed.id())
            && entry.is_some_and(|entry| entry.container.size.is_some())
    }

    /// Test one entry. `None` if that takes too much, or it cannot be tested.
    fn test(
        alone: &ArchiveSnapshot,
        entry: EntryId,
        request: &OpenRequest<'_>,
    ) -> Result<Option<TestReport>, ArchiveError> {
        let limits = StreamLimits {
            max_entry_bytes: Self::DECODED,
            max_total_bytes: Self::DECODED,
            decoder_memory: request.limits.decoder_memory,
            ..StreamLimits::user_started()
        };
        let mut report = |progress: TestProgress| {
            request.progress.report(OpenProgress::bytes(
                OpenPhase::Detecting,
                progress.bytes_done,
                None,
            ));
        };
        let cancel = request.budget.cancellation();
        let entries = BTreeSet::from([entry]);
        match test_archive(
            alone,
            &entries,
            IntegrityMode::Test,
            &limits,
            cancel,
            &mut report,
        ) {
            Ok(report) => {
                let is_known = report.stopped.is_none()
                    && !(report.entries.iter())
                        .any(|entry| matches!(entry.verdict, EntryVerdict::Skipped { .. }));
                Ok(is_known.then_some(report))
            }
            Err(ArchiveError::Cancelled) => Err(ArchiveError::Cancelled),
            Err(_) => Ok(None),
        }
    }

    /// Whether the file can be the end of an archive and one by itself: these
    /// formats have nothing at their start but the header of the first item.
    fn can_be_a_rest(
        self,
        alone: &ArchiveSnapshot,
        joined: &super::JoinedSource,
    ) -> Result<bool, ArchiveError> {
        let format = alone.capabilities().format.id.as_str();
        let family = format.split('-').next().unwrap_or(format);
        Ok(self.index > 0
            && matches!(family, "tar" | "cpio" | "lha" | "arc")
            && Self::stream(joined, self.start)?.is_none())
    }

    /// Whether the first file of the set is a complete archive, so that the
    /// others are files of their own. This one is an archive or not: a disk
    /// image can have all of its files in the first part, and only empty space
    /// in the others.
    fn follows_a_whole_file(
        self,
        open: &dyn Fn(&Path) -> Result<ArchiveSnapshot, ArchiveError>,
        is_archive: bool,
        joined: &super::JoinedSource,
        request: &OpenRequest<'_>,
    ) -> Result<bool, ArchiveError> {
        let first = Self::at(joined, 0);
        if let Some(format) = Self::stream(joined, 0)? {
            if Self::stream(joined, first.length)? == Some(format) {
                return Ok(true);
            }
            if first.length > Self::LOOKED_AT {
                return Ok(false);
            }
        }
        let files = joined.parts().files();
        let Some(file) = files.first() else {
            return Ok(false);
        };
        let first_file = match open(file.path()) {
            Ok(snapshot) => snapshot,
            Err(ArchiveError::Cancelled) => return Err(ArchiveError::Cancelled),
            Err(_) => return Ok(false),
        };
        let capabilities = first_file.capabilities();
        let has_end = if is_archive {
            // Nothing says where these end, so the first part looks complete.
            !matches!(
                capabilities.format.id.as_str(),
                "cd-sectors" | "uefi" | "mbox"
            )
        } else {
            let provider = capabilities.provider.as_str();
            provider == STREAM_PROVIDER || Self::WITH_END.contains(&provider)
        };
        Ok(has_end && first.end(&first_file, joined, request)? == End::Here)
    }

    /// Whether the archive in the joined files is the one of this file.
    fn belongs(self, alone: &ArchiveSnapshot, joined: &ArchiveSnapshot) -> bool {
        let sound = |snapshot: &ArchiveSnapshot| {
            let entries = snapshot.entries.iter();
            entries.filter(|entry| entry.warnings.is_empty()).count()
        };
        let is_damaged = |snapshot: &ArchiveSnapshot| snapshot.session.damage().is_some();
        if self.index == 0 {
            // An installer lists its files, and the program its own parts.
            if Self::has_data_behind(alone)
                && alone.capabilities().format.id != joined.capabilities().format.id
            {
                return lists_all(joined);
            }
            // The other files do not repair an archive that is damaged and has
            // its end in this one.
            let adds_nothing = same_entries(alone, joined)
                && sound(alone) == sound(joined)
                && is_damaged(alone) == is_damaged(joined);
            return !adds_nothing && sound(joined) >= sound(alone);
        }
        // Its items are in the joined list behind the ones of the other files.
        let Some(first) = alone.entries.first() else {
            return lists_all(joined);
        };
        let at = self.start.saturating_add(first.local_header_offset);
        let from = joined.entries.iter().position(|entry| {
            entry.local_header_offset == at && entry.raw_name_hex == first.raw_name_hex
        });
        if let Some(from) = from.filter(|from| *from > 0) {
            let rest = &joined.entries[from..];
            let mut names = rest.iter().zip(&alone.entries);
            return rest.len() >= alone.entries.len()
                && names.all(|(joined, alone)| joined.raw_name_hex == alone.raw_name_hex);
        }
        !lists_all(alone) && lists_all(joined)
    }
}

/// What to say about a cabinet that is one of several in a program.
fn other_cabinets(detection: &Detection, chosen: &Interpretation) -> Option<String> {
    let is_like = |item: &&Interpretation| {
        item.format == CABINET && matches!(item.route, Route::AfterProgram { .. })
    };
    is_like(&chosen).then_some(())?;
    let found = || detection.interpretations.iter().filter(is_like);
    let number = found().filter(|item| item.offset <= chosen.offset).count();
    let count = found().count();
    (count > 1).then(|| {
        format!(
            "The program has {count} cabinets, and this is number {number}. Open As shows the others."
        )
    })
}

/// `snapshot` with the number of files that are named like it.
fn beside_others(mut snapshot: ArchiveSnapshot, count: usize) -> ArchiveSnapshot {
    let layers = snapshot
        .location
        .as_mut()
        .map(|location| &mut location.layers);
    if let Some(layer) = layers.and_then(|layers| layers.last_mut()) {
        layer.neighbors = Some(count);
    }
    snapshot
}

/// Whether nothing says that the list lacks files.
fn lists_all(snapshot: &ArchiveSnapshot) -> bool {
    let session = &snapshot.session;
    let has_end = |caution: &String| caution != tar::NO_END_MARKER;
    session.damage().is_none()
        && !session.contents_in_doubt()
        && session.cautions().iter().all(has_end)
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
        &file_name(&super::split::joined_name(path)),
        request.budget,
        request.limits,
    ) {
        Ok(detection) => Ok(detection.interpretations),
        Err(ArchiveError::Cancelled) => Err(ArchiveError::Cancelled),
        Err(_) => Ok(Vec::new()),
    }
}

/// Whether an archive that opened from a file alone is known to end there.
/// A compressed stream opens by its first bytes, wherever it ends, and an
/// archive that starts with its list says that it is cut.
fn ends_in_the_file(alone: &ArchiveSnapshot) -> bool {
    alone.capabilities().provider != crate::archive::stream::STREAM_PROVIDER
        && alone.session.damage().is_none()
}

/// Whether the compressed stream that opened from the file alone, named as
/// part `split.index` of a split, also ends there. `None` when only reading more
/// than [`Part::LOOKED_AT`] can tell. A `.Z` does not say where it ends, but a
/// later part of one would not start as a `.Z` does.
fn is_whole_stream(
    alone: &ArchiveSnapshot,
    split: &super::SplitName,
    request: &OpenRequest<'_>,
) -> Result<Option<bool>, ArchiveError> {
    let capabilities = alone.capabilities();
    if capabilities.provider != STREAM_PROVIDER {
        return Ok(Some(false));
    }
    if capabilities.format.id == StreamFormat::Compress.id() {
        return Ok(Some(split.index > 1));
    }
    let Some(entry) = alone.entries.first() else {
        return Ok(Some(false));
    };
    if Part::has_index(alone) {
        return Ok(Some(true));
    }
    if entry.compressed_size > Part::LOOKED_AT {
        return Ok(None);
    }
    let report = Part::test(alone, entry.id, request)?;
    Ok(report.map(|report| {
        report.damaged == 0 && report.not_tested == 0 && report.archive_damage.is_none()
    }))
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
    let name = split.joined();
    let mut source: Arc<dyn ReadSource> = Arc::new(joined);
    let mut uncharged = 0;
    // An installer is found by a search through a file. Every reader of a program
    // needs the copy anyway.
    if !request.in_place && super::detect::is_searched(&source, &name)? {
        let range = (0, source.len());
        let (copy, read) = copy_parts(&source, range, &name, request)?;
        source = Arc::new(CopiedParts {
            parts: source,
            copy,
        });
        uncharged = read;
    }
    match open_detected(registry, source, &name, path, None, &joined_request) {
        Ok(mut snapshot) => {
            if uncharged > 0 {
                snapshot = snapshot.with_uncharged_read(uncharged);
            }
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

/// The parts of a split with their private copy, which is read in their place.
#[derive(Debug)]
struct CopiedParts {
    parts: Arc<dyn ReadSource>,
    copy: Arc<dyn ReadSource>,
}

impl ReadSource for CopiedParts {
    fn len(&self) -> u64 {
        self.copy.len()
    }
    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        self.copy.read_at(offset, buffer)
    }
    fn identity(&self) -> &SourceIdentity {
        self.copy.identity()
    }
    fn check_unchanged(&self) -> Result<(), ArchiveError> {
        self.copy.check_unchanged()
    }
    fn check_private_copy(&self) -> Result<(), ArchiveError> {
        self.copy.check_private_copy()
    }
    fn host_window(&self) -> Option<Result<super::HostWindow, ArchiveError>> {
        self.copy.host_window()
    }
    fn joined_parts(&self) -> usize {
        self.parts.joined_parts()
    }
    fn joined_modified(&self) -> Option<std::time::SystemTime> {
        self.parts.joined_modified()
    }
    fn set_files(&self) -> Vec<PathBuf> {
        self.parts.set_files()
    }
}

/// Copy a range of the joined parts into a private file. The result is the copy,
/// and how much was read without a charge to the budget of the open: joining a
/// split is work the user started by opening it. Like extraction, the copy is not
/// held to an open's default size or time limit. It shows its progress, stops when
/// cancelled, at an explicit spool limit, or while its volume keeps its free-space
/// reserve. What it read still counts in what the open read.
fn copy_parts(
    source: &Arc<dyn ReadSource>,
    range: (u64, u64),
    name: &str,
    request: &OpenRequest<'_>,
) -> Result<(Arc<dyn ReadSource>, u64), ArchiveError> {
    let own = request.default_limits.then(|| {
        TraversalBudget::new(
            TraversalLimits {
                time_limit: Duration::MAX,
                ..TraversalLimits::default()
            },
            request.budget.cancellation(),
        )
    });
    let (budget, limit) = match &own {
        Some(own) => (own, request.spool_limit.unwrap_or(u64::MAX)),
        None => (request.budget, request.spool_limit()),
    };
    // The copy takes the latest time of the parts, so its archive keeps its
    // revision while they stay.
    let writer = SpoolWriter::create(budget, name, Some(range.1), limit)?
        .with_progress(&request.progress)
        .with_modified(source.joined_modified());
    let copy = spool_window(source, range, budget, writer)?;
    Ok((copy, own.map_or(0, |own| own.usage().read_bytes)))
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
            "named as a part; {} parts join into {} bytes",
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
    let outer = parent
        .as_ref()
        .and_then(|parent| parent.snapshot.location.as_ref())
        .map(|location| (location.file.as_str(), &location.layers[..]));
    let items = detection.interpretations.iter().collect();
    let within = Within::new(request.level, items, name, outer);
    let chosen = choose(&detection, request.open_as, &within)?.clone();
    within.check(&chosen)?;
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
        ) if contents && within.has(&outer) => {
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
        (Err(ArchiveError::InvalidArchive(reason)), Some(stream)) if within.has(&stream) => {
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

/// Which readings of a file the level of the app has.
struct Within<'a> {
    level: Level,
    /// All readings that were found.
    items: Vec<&'a Interpretation>,
    /// The formats around the file, the outermost first.
    around: Vec<&'a str>,
}

impl<'a> Within<'a> {
    fn new(
        level: Level,
        items: Vec<&'a Interpretation>,
        name: &str,
        outer: Option<(&'a str, &'a [SourceLayerInfo])>,
    ) -> Self {
        let mut around = Vec::new();
        // An image that can be written to is known only by its name.
        let mut add = |name: &str, format: Option<&'a str>| {
            around.extend(level::is_image_name(name).then_some(IMAGE));
            around.extend(format);
        };
        if let Some((file, layers)) = outer {
            for layer in layers {
                let name = layer.entry.as_ref().map_or(file, |entry| &entry.name);
                add(name, Some(&layer.format));
            }
        }
        add(name, None);
        // Another view of an image is still that image.
        let recognized = items
            .iter()
            .filter(|item| item.confidence == Confidence::Signature);
        around.extend(recognized.map(|item| item.format.as_str()));
        Self {
            level,
            items,
            around,
        }
    }

    fn needed(&self, chosen: &Interpretation) -> Level {
        if tar::TarVariant::from_id(&chosen.format).is_none() {
            return level::needed(&chosen.format, self.around.iter().copied());
        }
        match self.stream_around(chosen) {
            Some((stream, _)) => level::tar_level(stream),
            None => Level::Free,
        }
    }

    /// The compressed stream that holds `chosen`.
    fn stream_around(&self, chosen: &Interpretation) -> Option<(StreamFormat, &'a str)> {
        if chosen.confidence != Confidence::Payload {
            return None;
        }
        self.items.iter().find_map(|item| {
            let stream = StreamFormat::ALL
                .into_iter()
                .find(|stream| stream.id() == item.format)?;
            Some((stream, item.label.as_str()))
        })
    }

    fn has(&self, chosen: &Interpretation) -> bool {
        self.level.includes(self.needed(chosen))
    }

    fn check(&self, chosen: &Interpretation) -> Result<(), ArchiveError> {
        let level = self.needed(chosen);
        if self.level.includes(level) {
            return Ok(());
        }
        let label = match self.stream_around(chosen) {
            Some((_, stream)) => format!("{} in a {stream}", chosen.label),
            None => chosen.label.clone(),
        };
        Err(ArchiveError::NeedsLevel {
            format: chosen.format.clone(),
            label,
            level,
        })
    }
}

/// What stands for an image that has only the name of one.
const IMAGE: &str = "dmg";

fn choose<'a>(
    detection: &'a Detection,
    open_as: Option<&str>,
    within: &Within<'_>,
) -> Result<&'a Interpretation, ArchiveError> {
    if let Some(choice) = open_as {
        return detection.find(choice);
    }
    let items = &detection.interpretations;
    match detection.default {
        // A program that extracts itself is the archive in it for a level that does
        // not look into programs.
        Some(index) if detection.program.is_some() && !within.has(&items[index]) => Ok(items
            .iter()
            .find(|item| item.confidence == Confidence::Structure && within.has(item))
            .unwrap_or(&items[index])),
        Some(index) => Ok(&items[index]),
        None if items.is_empty() => Err(unrecognized()),
        None => {
            let kept: Vec<_> = items.iter().filter(|item| within.has(item)).collect();
            match kept[..] {
                // The caller names what it needs.
                [] => Ok(&items[0]),
                [only] if items.len() > 1 => Ok(only),
                _ => Err(ArchiveError::InterpretationRequired {
                    interpretations: kept.into_iter().cloned().collect(),
                    choice: None,
                }),
            }
        }
    }
}

/// Fail with [`ArchiveError::NeedsLevel`] when an open of the file at `path` would do
/// so. Nothing of the archive is read but what recognizes it.
pub(in crate::archive) fn check_level(
    registry: &ProviderRegistry,
    path: &Path,
    level: Level,
    budget: &TraversalBudget,
) -> Result<(), ArchiveError> {
    let source: Arc<dyn ReadSource> = Arc::new(HostFile::open_selected(path)?);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let detection = detect(registry, &source, &name, budget, &ArchiveLimits::default())?;
    let items = detection.interpretations.iter().collect();
    let within = Within::new(level, items, &name, None);
    let chosen = choose(&detection, None, &within)?;
    within.check(chosen)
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
    let opened = match chosen.route {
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
            // A new file would have to begin with the program in the first part.
            saveable = joined < 2;
            attempt?.ok_or_else(unrecognized)?
        }
        Route::Window | Route::ZipWindow { .. } => {
            let selected_window = |mut window: super::SourceWindow| {
                if let Route::ZipWindow {
                    directory_end,
                    first_entry,
                } = chosen.route
                {
                    window.end_record = Some(directory_end);
                    window.first_entry = first_entry;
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
                        request.policy,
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
                    let range = (chosen.offset, chosen.length);
                    let mut mark_warning = None;
                    let spool = if joined > 1 {
                        let (spool, read) = copy_parts(source, range, name, request)?;
                        uncharged = read;
                        spool
                    } else {
                        let limit = request.spool_limit();
                        let writer = SpoolWriter::create(budget, name, Some(range.1), limit)?
                            .with_progress(&request.progress);
                        if let Some(host) = &host {
                            // A partition may open in place and then require a
                            // private file for its contents (such as a TAR).
                            let mark = super::super::DownloadMark::read(&host.file, &host.path)?;
                            mark_warning = keep_download_mark(mark, &writer);
                        } else if let Some(origin) = source.image_origin() {
                            mark_warning = keep_download_mark(origin.mark()?, &writer);
                        }
                        spool_window(source, range, budget, writer)?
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
        None if request.in_place && joined > 1 => Some(format!(
            "This {} archive was just written in {joined} volumes and is read where they are. Open it again to change it and save it as a new file.",
            chosen.label
        )),
        None if source.in_place_set().is_some() => Some(format!(
            "This {} archive is split into {joined} volumes. ArcForge reads a split archive but does not change it; extract its files to work with them.",
            chosen.label
        )),
        None if source.lent() => Some(format!(
            "This {} archive was read from a stream a preview host lent. It is shown read-only.",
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
    let checks_origin = origin.is_some() || parent.is_some() || joined > 1 || source.lent();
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
    let outer = parent
        .as_ref()
        .map(|parent| SourceFiles::of(parent.snapshot));
    layers.push(SourceLayerInfo {
        entry: parent.map(|parent| parent.entry),
        interpretation: chosen.clone(),
        format: opened.format.clone(),
        read_only,
        alternatives: detection.alternatives(chosen),
        neighbors: None,
    });
    let location = SourceLocation { file, layers };
    let mut opened = opened;
    opened.contents.warnings.extend(warning);
    opened
        .contents
        .warnings
        .extend(other_cabinets(detection, chosen));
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
        .with_outer(outer)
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
    let range = (chosen.offset, chosen.length);
    let spool = spool_window(source, range, &copying, writer)?;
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

/// Copy only the chosen range. The caller set the writer's budget, time
/// and download mark before the first byte was written.
fn spool_window(
    source: &Arc<dyn ReadSource>,
    (offset, length): (u64, u64),
    budget: &TraversalBudget,
    mut writer: SpoolWriter,
) -> Result<Arc<dyn ReadSource>, ArchiveError> {
    let slice: Arc<dyn ReadSource> =
        Arc::new(SourceSlice::new(Arc::clone(source), offset, length)?);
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
        .map_err(|error| parent.or_changed(error))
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
    open_nested_with(registry, parent, entry, request, &mut diagnosis).map_err(|error| {
        let error = parent.or_changed(error);
        // What it is now says nothing about the copy.
        let diagnosis = diagnosis.filter(|_| error != ArchiveError::SourceChanged);
        Box::new(NestedOpenFailure { error, diagnosis })
    })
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
    let child = child.with_notes_of(parent);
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
    let origin = entry_origin(parent, entry)?;
    if let Some(source) = direct_source(parent, entry, &origin, request)? {
        return Ok((source, None));
    }
    let EntryOrigin {
        name,
        expected,
        backing,
        identity,
    } = origin;
    // Determine available temporary space before the reservation. The
    // stream's output limit includes the space reserved for this copy.
    let limit = request.spool_limit();
    // The parent's decoders copy the entry, with the memory the request
    // gives them; the child's own open below takes `request.limits`.
    let copy_memory = request.copy_memory.unwrap_or(request.limits.decoder_memory);
    let limits = budget.stream_limits(limit, copy_memory);
    // A parent that keeps its source can tell that it did not change
    // since the copy was made.
    let copied = request
        .copied
        .filter(|copy| parent.origin.is_some() && copy.is_copy_of(parent, entry));
    if let Some(copy) = copied {
        let mut writer = SpoolWriter::create(budget, &name, Some(copy.size()), limit)?
            .with_progress(&request.progress);
        // The volume of the copy may keep no marks. The archive still has
        // its own, and this copy must carry it or say that it cannot.
        let mark = if copy.lost_download_mark() {
            super::super::begin_stream(parent, &limits, budget.cancellation())?.download_mark()?
        } else {
            copy.download_mark().cloned()
        };
        let warning = keep_download_mark(mark, &writer);
        budget.charge_read(copy.copy_to(&mut writer)?)?;
        return finish_copy(writer, &name, identity, backing).map(|spool| (spool, warning));
    }
    let _workspace = budget.reserve_memory(parent.session.copy_workspace(entry)?)?;
    let mut writer = SpoolWriter::create(budget, &name, expected, limit)?;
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
    finish_copy(writer, &name, identity, backing).map(|spool| (spool, warning))
}

/// A file in an archive, before anything of it is read.
struct EntryOrigin {
    name: String,
    /// Its recorded size.
    expected: Option<u64>,
    /// The file or the bytes that the archive is read from.
    backing: Arc<dyn ReadSource>,
    identity: SourceIdentity,
}

fn entry_origin(parent: &ArchiveSnapshot, entry: EntryId) -> Result<EntryOrigin, ArchiveError> {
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
    Ok(EntryOrigin {
        name,
        expected: record.container.size,
        backing,
        identity,
    })
}

/// The bytes of `entry` where they are, to open an archive in them without
/// a copy: a disk that an image describes, or a checked range.
fn direct_source(
    parent: &ArchiveSnapshot,
    entry: EntryId,
    origin: &EntryOrigin,
    request: &OpenRequest<'_>,
) -> Result<Option<Arc<dyn ReadSource>>, ArchiveError> {
    let EntryOrigin {
        expected,
        backing,
        identity,
        ..
    } = origin;
    if let Some(mapped) = parent
        .session
        .mapped_entry(entry, backing, identity, request)?
    {
        if *expected != Some(mapped.len()) || mapped.image_origin().is_none() {
            return Err(ArchiveError::InvalidArchive(
                "invalid logical disk source".into(),
            ));
        }
        mapped.check_unchanged()?;
        Ok(Some(mapped))
    } else if let Some(window) = parent.session.entry_window(entry)? {
        // Only a checked, direct extent qualifies. The provider reads it
        // through a bounded window, or the usual copy step in
        // open_interpretation supplies a file containing just these bytes.
        if *expected != Some(window.len()) || window.len() >= backing.len() {
            return Err(ArchiveError::InvalidArchive(
                "invalid nested source window".into(),
            ));
        }
        let slice = SourceSlice::new(Arc::clone(backing), window.start(), window.len())?
            .with_identity(identity.clone());
        slice.check_unchanged()?;
        Ok(Some(Arc::new(slice)))
    } else {
        Ok(None)
    }
}

/// Every valid interpretation of the file `entry` of `parent`, found by
/// reading a few parts of it where it is in the archive (#1057). Nothing is
/// decoded and no copy is made. `None` when that is not possible: the entry
/// is compressed, encrypted or in several pieces, so only a copy can tell.
///
/// No checksum is compared. An open that follows reads the entry itself and
/// checks it.
pub fn detect_entry(
    registry: &ProviderRegistry,
    parent: &ArchiveSnapshot,
    entry: EntryId,
    budget: &TraversalBudget,
    limits: &ArchiveLimits,
) -> Result<Option<Detection>, ArchiveError> {
    budget.check()?;
    parent.check_backing()?;
    let origin = entry_origin(parent, entry)?;
    let policy = FilenamePolicy::default();
    let request = OpenRequest::new(&policy, limits, budget);
    let source = match direct_source(parent, entry, &origin, &request)? {
        Some(source) => source,
        None => {
            let stored = Arc::clone(&parent.session).stored_source(
                entry,
                &parent.policy,
                limits,
                budget.cancellation(),
                origin.identity,
            )?;
            let Some(stored) = stored else {
                return Ok(None);
            };
            stored
        }
    };
    let found = detect(registry, &source, &origin.name, budget, limits)?;
    origin.backing.check_unchanged()?;
    Ok(Some(found))
}

/// The private copy of the entry `name`, once its bytes are written and the
/// file `backing` it came from is still the same.
fn finish_copy(
    writer: SpoolWriter,
    name: &str,
    identity: SourceIdentity,
    backing: Arc<dyn ReadSource>,
) -> Result<Arc<dyn ReadSource>, ArchiveError> {
    backing.check_unchanged()?;
    let enclosing = backing.identity().clone();
    let spool = writer.finish(identity, Some(backing))?;
    // Cycle protection: an entry whose bytes are an archive it is inside
    // would open inside itself forever.
    if enclosing.repeats_copy(spool.len(), spool.crc32()) {
        return Err(ArchiveError::InvalidArchive(format!(
            "“{name}” holds the same bytes as an archive it is inside, so opening it would repeat that archive without end"
        )));
    }
    Ok(Arc::new(spool))
}

/// A file of an archive and its bytes.
#[cfg(not(arcforge_variant = "unpacker-free"))]
type Member = (EntryId, Arc<dyn ReadSource>);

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
                // The last one of a name is what `tar` leaves in a folder.
                files.insert(path.to_ascii_lowercase(), file.id);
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

    /// The folder of the archive in the parent.
    #[cfg(not(arcforge_variant = "unpacker-free"))]
    pub(in crate::archive) fn folder(&self) -> Vec<String> {
        let path = self.parent.entry(self.entry);
        let path = path.map_or("", |entry| entry.name.display.as_str());
        let mut folder: Vec<String> = path.split('/').map(String::from).collect();
        folder.pop();
        folder
    }

    /// The archive itself in the parent.
    #[cfg(not(arcforge_variant = "unpacker-free"))]
    pub(in crate::archive) fn itself(&self) -> EntryId {
        self.entry
    }

    /// The other partitions of the disk image that the archive is a partition of.
    #[cfg(not(arcforge_variant = "unpacker-free"))]
    pub(in crate::archive) fn partitions(&self) -> Result<Vec<Arc<dyn ReadSource>>, ArchiveError> {
        let mut found = Vec::new();
        for entry in &self.parent.entries {
            self.request.budget.check()?;
            if entry.id != self.entry && self.parent.session.entry_window(entry.id)?.is_some() {
                found.push(entry_source(self.parent, entry.id, self.request)?.0);
            }
        }
        Ok(found)
    }

    /// The file at `path` from the root of the parent. Of several with one
    /// name the last one counts, as for a program that extracts them all.
    #[cfg(not(arcforge_variant = "unpacker-free"))]
    pub(in crate::archive) fn open_at(&self, path: &str) -> Result<Option<Member>, ArchiveError> {
        self.request.budget.check()?;
        let files = || {
            let entries = self.parent.entries.iter().rev();
            entries.filter(|entry| entry.kind == EntryKind::File)
        };
        let Some(found) = files()
            .find(|entry| entry.name.display == path)
            .or_else(|| files().find(|entry| entry.name.display.eq_ignore_ascii_case(path)))
        else {
            return Ok(None);
        };
        entry_source(self.parent, found.id, self.request)
            .map(|(source, _)| Some((found.id, source)))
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
