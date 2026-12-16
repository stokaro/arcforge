//! One decode of a solid stream for an extraction that reads its `._`
//! members first.
//!
//! Under Apply and Leave Out an extraction reads the AppleDouble members of
//! its selection before it plans, since what they hold decides the plan. In
//! a solid 7z block or a solid RAR a member is reached only by decoding what
//! is stored before it. This read keeps that work: it goes through the
//! archive in order up to the last member it needs, and writes each
//! selected file it decodes on the way to a hidden stage outside the
//! destination. The stream stays open after the last member, and the
//! extraction goes on from there once its plan is checked and, in the
//! desktop, reviewed. It moves each staged file into place with the plan's
//! choices, or copies it where a move would not give the file what one
//! created there gets. What is left in the stage, such as a file the plan
//! skips, is removed with it, as it is on Cancel or a failure.
//!
//! The stage is on the destination's volume, so a staged file is moved by
//! a rename. On macOS and Linux it is in a protected folder elsewhere on
//! that volume. On Windows it is a hidden folder beside the destination's
//! files, in the folder a new destination is made in or the existing
//! destination, and its files are open for exclusive writing and renaming,
//! as a replacement's copy is; each is marked with the download mark
//! through its path in the stage. A renamed file keeps the permissions it
//! got where it was created, so a file is moved only where that gives it
//! what one created in its folder gets, and copied elsewhere.
//!
//! When no stage can be made, the staged files would not fit with the free
//! space reserve, or a read fails, the read ends and the members are read
//! in a pass of their own, as they were before: the extraction then decodes
//! again, and behaves as it always did.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::{self, Seek as _, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use cap_std::fs::{Dir, File};

use super::super::apple_double_index::{Limited, MembersRead, member_content, readable_members};
use super::{
    AppleDoubleChoice, ArchiveError, ArchiveSnapshot, CancellationToken, EntryAccess, EntryId,
    EntryKind, EntryLink, EntryStream, ExtractionOptions, Placement, StreamLimits, StreamProgress,
    StreamedEntry, begin_stream,
};
use crate::archive::free_space::{self, SpaceGuard};
use crate::archive::{ArchiveStream, DownloadMark, StreamTotals};

/// The first part of a stage's name: a later run removes one a crash left.
pub(super) const PREFIX: &str = ".arcforge-spool-";

/// Whether `name` is that of a file in a stage: a number and `.part`.
#[cfg(any(unix, windows))]
pub(super) fn is_staged_name(name: &str) -> bool {
    name.strip_suffix(".part").is_some_and(|number| {
        !number.is_empty() && number.len() <= 20 && number.bytes().all(|byte| byte.is_ascii_digit())
    })
}

/// Where the extraction a read serves writes. The stage goes on that
/// folder's volume.
#[derive(Clone, Copy, Debug)]
pub(super) struct Target<'a> {
    pub destination: &'a Path,
    pub placement: Placement,
    pub apple_double: AppleDoubleChoice,
}

/// A read that went up to the last member, with its stream still open.
pub(super) struct Spool<'s> {
    stream: ArchiveStream<'s>,
    staging: Rc<Staging>,
    destination: PathBuf,
    placement: Placement,
    apple_double: AppleDoubleChoice,
}

impl<'s> Spool<'s> {
    /// Whether an extraction into `destination` with `options` can go on
    /// from this read: what was staged, and where, depends on the
    /// destination, the placement and what happens to the `._` members.
    pub(super) fn serves(&self, destination: &Path, options: &ExtractionOptions) -> bool {
        self.destination == destination
            && self.placement == options.placement
            && self.apple_double == options.apple_double
    }

    /// Whether each staged file among `entries`, the planned entries,
    /// would be moved into place: the folder it goes to, or the nearest of
    /// its folders that exists, takes a rename from the stage. `folder` is
    /// the folder the extraction writes in, and `existing` says that it is
    /// the destination itself; a new destination and the folders in it
    /// are made in `folder` and take what it gives.
    #[cfg(any(unix, windows))]
    pub(super) fn moves_all<'e>(
        &self,
        folder: &Dir,
        existing: bool,
        entries: impl IntoIterator<Item = &'e super::PlannedExtractionEntry>,
    ) -> bool {
        let files = self.staging.files.borrow();
        let mut known: HashMap<&str, bool> = HashMap::new();
        // A staged link is read, not moved.
        for entry in entries
            .into_iter()
            .filter(|entry| entry.kind == EntryKind::File)
        {
            let Some(staged) = files.get(&entry.entry_id) else {
                continue;
            };
            let parent = match entry.path.rsplit_once('/') {
                Some((parent, _)) if existing => parent,
                _ => "",
            };
            let moves = *known.entry(parent).or_insert_with(|| {
                nearest_folder(folder, parent)
                    .and_then(|nearest| self.staging.stage.moves_into(&staged.file, &nearest))
                    .unwrap_or(false)
            });
            if !moves {
                return false;
            }
        }
        true
    }

    /// The stream that goes on where the read stopped, and the staged
    /// files, once the source is checked again: a change while the plan
    /// was reviewed fails here, before anything is written.
    pub(super) fn resume(
        self,
        snapshot: &'s ArchiveSnapshot,
        limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<(ArchiveStream<'s>, Rc<Staging>), ArchiveError> {
        begin_stream(snapshot, limits, cancel)?.finish()?;
        let base = self.stream.totals().bytes_written;
        let staging = Rc::clone(&self.staging);
        let stream = Box::new(Spooled {
            inner: self.stream,
            staging: self.staging,
            base,
            served: 0,
        });
        Ok((stream, staging))
    }
}

/// The folder at `path` below `folder`, or the nearest of its folders that
/// exists. A link on the way is not followed.
#[cfg(any(unix, windows))]
fn nearest_folder(folder: &Dir, path: &str) -> io::Result<Dir> {
    let mut nearest = folder.try_clone()?;
    for component in path.split('/').filter(|component| !component.is_empty()) {
        match super::open_search_directory(&nearest, component) {
            Ok(next) => nearest = next,
            Err(error) if error.kind() == io::ErrorKind::NotFound => break,
            Err(error) => return Err(error),
        }
    }
    Ok(nearest)
}

/// A file the read staged.
pub(super) struct Staged {
    pub name: String,
    pub file: File,
    pub size: u64,
    /// The CRC32 of the staged bytes, computed as they were written.
    crc32: u32,
    /// The stream verified the entry's checksum.
    pub verified: bool,
}

/// The files a read staged and their stage, shared by the stream that
/// serves them and the extraction that moves them into place.
pub(super) struct Staging {
    stage: Stage,
    files: RefCell<HashMap<EntryId, Staged>>,
    next: Cell<u64>,
    closed: Cell<bool>,
}

impl Staging {
    fn new(stage: Stage) -> Self {
        Self {
            stage,
            files: RefCell::default(),
            next: Cell::new(0),
            closed: Cell::new(false),
        }
    }

    /// Remove the staged files the extraction does not read, at once, so
    /// that their space is free before it writes.
    pub(super) fn keep_only(&self, read: impl Fn(EntryId) -> bool) {
        let mut files = self.files.borrow_mut();
        let left: Vec<EntryId> = files.keys().copied().filter(|&id| !read(id)).collect();
        for id in left {
            if let Some(staged) = files.remove(&id) {
                self.discard(staged);
            }
        }
    }

    /// The bytes the staged files among `entries` hold, which their move
    /// into place does not need again.
    pub(super) fn bytes_of(&self, entries: impl IntoIterator<Item = EntryId>) -> u64 {
        let files = self.files.borrow();
        entries
            .into_iter()
            .filter_map(|id| files.get(&id))
            .fold(0, |total, staged| total.saturating_add(staged.size))
    }

    /// The folder that holds the staged files by name.
    #[cfg(any(unix, windows))]
    pub(super) fn dir(&self) -> &Dir {
        self.stage.dir()
    }

    /// The stage's path, through which a staged file gets the download
    /// mark.
    #[cfg(windows)]
    pub(super) fn path(&self) -> &Path {
        &self.stage.path
    }

    /// Take staged entry `id` out, to move it into `directory`, when a move
    /// gives it what a file created there gets: the folder's group and, on
    /// Linux, its default ACL; on Windows the access entries and label the
    /// folder passes to its files. macOS applies an inherited ACL by
    /// creation only, so the caller applies the folder's before the move.
    /// `None` leaves the entry to be copied from the stage.
    #[cfg(any(unix, windows))]
    pub(super) fn take_movable(&self, id: EntryId, directory: &Dir) -> Option<Staged> {
        let movable = {
            let files = self.files.borrow();
            let staged = files.get(&id)?;
            self.stage
                .moves_into(&staged.file, directory)
                .unwrap_or(false)
        };
        movable
            .then(|| self.files.borrow_mut().remove(&id))
            .flatten()
    }

    /// Return a staged file that [`Self::take_movable`] took out and that
    /// could not be moved after all, to be copied.
    #[cfg(any(unix, windows))]
    pub(super) fn put_back(&self, id: EntryId, staged: Staged) {
        self.files.borrow_mut().insert(id, staged);
    }

    /// Remove a staged file that is no longer needed.
    pub(super) fn discard(&self, staged: Staged) {
        let Staged { name, file, .. } = staged;
        self.stage.remove(&name, file);
    }

    /// Remove every staged file that is left, and the stage, adding a
    /// warning for what could not be removed.
    pub(super) fn close(&self, warnings: &mut Vec<String>) {
        if self.closed.replace(true) {
            return;
        }
        let files = std::mem::take(&mut *self.files.borrow_mut());
        for (_, staged) in files {
            self.discard(staged);
        }
        self.stage.close(warnings);
    }

    fn create(&self) -> io::Result<(String, File)> {
        let number = self.next.get();
        self.next.set(number + 1);
        let name = format!("{number}.part");
        let file = self.stage.create(&name)?;
        Ok((name, file))
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        self.close(&mut Vec::new());
    }
}

/// The folder the staged files are in.
#[cfg(unix)]
struct Stage {
    private: super::PrivateStage,
    /// The folder the stage was made for: its files get that folder's
    /// group and inherited permissions.
    folder: Dir,
}

#[cfg(unix)]
impl Stage {
    fn make(target: Target<'_>) -> Option<Self> {
        let (folder, path) = target_folder(target)?;
        let homes = super::StageHomes::new(&path);
        let private = super::PrivateStage::outside(&folder, &path, PREFIX, &homes).ok()?;
        Some(Self { private, folder })
    }

    fn dir(&self) -> &Dir {
        &self.private.directory
    }

    fn create(&self, name: &str) -> io::Result<File> {
        super::create_file_with_read(self.dir(), name, true)
    }

    /// Whether `file`, staged here, gets by a move into `directory` the
    /// group and inherited permissions a file created there gets. The
    /// stage serves the folder it was made for, so a folder below that
    /// one with another encryption policy or project quota takes none.
    fn moves_into(&self, file: &File, directory: &Dir) -> io::Result<bool> {
        use cap_std::fs::MetadataExt;
        use rustix::fs::fstat;

        let target = directory.dir_metadata()?;
        if target.dev() != self.dir().dir_metadata()?.dev()
            || !super::stage::renames_alike(&self.folder, directory)?
        {
            return Ok(false);
        }
        let group = fstat(file)?.st_gid;
        #[cfg(any(target_os = "macos", target_os = "freebsd"))]
        {
            Ok(group == target.gid())
        }
        #[cfg(target_os = "linux")]
        {
            Ok(
                group == super::linux_relocated_stage_group(directory, &target)?
                    && super::linux_default_acl(directory)?
                        == super::linux_default_acl(self.dir())?,
            )
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "freebsd")))]
        {
            let _ = (group, target);
            Ok(false)
        }
    }

    fn remove(&self, name: &str, file: File) {
        let _ = super::remove_temporary(self.dir(), name, &file);
    }

    fn close(&self, warnings: &mut Vec<String>) {
        self.private.finish_cleanup(&self.folder, warnings);
    }
}

/// The folder the extraction into `target` writes in, opened, and its
/// path: for a new folder, the folder it is made in.
#[cfg(any(unix, windows))]
fn target_folder(target: Target<'_>) -> Option<(Dir, PathBuf)> {
    match target.placement {
        Placement::NewDirectory => {
            let parent = super::DestinationParent::open(target.destination, "").ok()?;
            Some((parent.parent, parent.parent_path))
        }
        Placement::ExistingDirectory => {
            let root = super::ExistingRoot::open(target.destination).ok()?;
            Some((root.dir, root.path))
        }
    }
}

/// The hidden folder the staged files are in, beside the destination's
/// files. Its handle keeps others from renaming or removing it.
#[cfg(windows)]
struct Stage {
    dir: Dir,
    path: PathBuf,
}

#[cfg(windows)]
impl Stage {
    fn make(target: Target<'_>) -> Option<Self> {
        let (folder, path) = target_folder(target)?;
        sweep(&folder);
        for _ in 0..100 {
            let name = super::random_stage_name(PREFIX, "").ok()?;
            match arcforge_platform_fs::create_stage_directory(&folder, &name) {
                Ok(directory) => {
                    return Some(Self {
                        dir: Dir::from_std_file(directory),
                        path: path.join(name),
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(_) => return None,
            }
        }
        None
    }

    fn dir(&self) -> &Dir {
        &self.dir
    }

    /// A file open for exclusive writing and renaming, as a replacement's
    /// copy is.
    fn create(&self, name: &str) -> io::Result<File> {
        use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt as _};
        use cap_std::fs::OpenOptionsExt as _;
        let mut options = cap_std::fs::OpenOptions::new();
        options
            .read(true)
            .write(true)
            .create_new(true)
            .follow(FollowSymlinks::No)
            .access_mode(arcforge_platform_fs::STAGED_ACCESS)
            .share_mode(arcforge_platform_fs::REPLACEMENT_SHARING);
        self.dir.open_with(name, &options)
    }

    /// Whether `file`, staged here, gets by a rename into `directory` what
    /// a file created there gets: the volume is the same, the folders pass
    /// the same access entries and label to their files, and both encrypt
    /// and compress new files alike. A renamed file keeps its encryption
    /// and compression, as it keeps its access entries.
    fn moves_into(&self, _file: &File, directory: &Dir) -> io::Result<bool> {
        use cap_fs_ext::MetadataExt as _;
        // FILE_ATTRIBUTE_COMPRESSED and FILE_ATTRIBUTE_ENCRYPTED.
        const PASSED_ON: u32 = 0x800 | 0x4000;
        if directory.dir_metadata()?.dev() != self.dir.dir_metadata()?.dev() {
            return Ok(false);
        }
        if arcforge_platform_fs::file_attributes(directory)? & PASSED_ON
            != arcforge_platform_fs::file_attributes(&self.dir)? & PASSED_ON
        {
            return Ok(false);
        }
        Ok(arcforge_platform_fs::file_inheritance(directory)?
            == arcforge_platform_fs::file_inheritance(&self.dir)?)
    }

    fn remove(&self, name: &str, file: File) {
        let _ = super::remove_temporary(self.dir(), name, &file);
    }

    /// Remove the folder once the handle that holds it closes. Every staged
    /// file is gone or moved by then.
    fn close(&self, warnings: &mut Vec<String>) {
        if let Err(error) = arcforge_platform_fs::discard_open_file(&self.dir) {
            warnings.push(format!(
                "Could not remove the staged files at {:?}: {error}",
                self.path
            ));
        }
    }
}

/// Remove the stages in `folder` that runs left when they ended, and return
/// how many: those that belong to this account, hold nothing but staged
/// files, and that no program holds open. A stage in use is held open, as
/// each of its files is, without letting others delete it.
#[cfg(windows)]
fn sweep(folder: &Dir) -> usize {
    let Ok(entries) = folder.entries() else {
        return 0;
    };
    entries
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.starts_with(PREFIX) && super::stage::is_stage_name(name))
        .filter(|name| remove_ended(folder, name).unwrap_or(false))
        .count()
}

/// Remove stage `name` in `folder` and its files, as [`sweep`] says.
#[cfg(windows)]
fn remove_ended(folder: &Dir, name: &str) -> io::Result<bool> {
    // The names are checked before anything is opened to be removed.
    let mut files = Vec::new();
    for entry in folder.read_dir(name)? {
        let entry = entry?;
        let Ok(file) = entry.file_name().into_string() else {
            return Ok(false);
        };
        if !entry.file_type()?.is_file() || !is_staged_name(&file) {
            return Ok(false);
        }
        files.push(file);
    }
    let stage = arcforge_platform_fs::open_for_removal(folder, name, true)?;
    if !arcforge_platform_fs::owned_by_current_user(&stage)? {
        return Ok(false);
    }
    // Every file is opened before any is removed, so one still held keeps
    // them all, and so does one that another account put there.
    let files = files
        .iter()
        .map(|file| arcforge_platform_fs::open_for_removal(&stage, file, false))
        .collect::<io::Result<Vec<_>>>()?;
    for file in &files {
        if !arcforge_platform_fs::owned_by_current_user(file)? {
            return Ok(false);
        }
    }
    for file in files {
        arcforge_platform_fs::discard_open_file(&file)?;
    }
    arcforge_platform_fs::discard_open_file(&stage)?;
    Ok(true)
}

/// No stage where there is no way to keep it from others.
#[cfg(not(any(unix, windows)))]
enum Stage {}

#[cfg(not(any(unix, windows)))]
impl Stage {
    fn make(_target: Target<'_>) -> Option<Self> {
        None
    }

    fn dir(&self) -> &Dir {
        match *self {}
    }

    fn create(&self, _name: &str) -> io::Result<File> {
        match *self {}
    }

    fn remove(&self, _name: &str, _file: File) {
        match *self {}
    }

    fn close(&self, _warnings: &mut Vec<String>) {
        match *self {}
    }
}

/// A writer that keeps the CRC32 of what passes through it.
struct Hashing<W> {
    inner: W,
    hasher: crc32fast::Hasher,
}

impl<W: Write> Write for Hashing<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self.inner.write(bytes)?;
        self.hasher.update(&bytes[..written]);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// Read `unread`, members whose bytes have not been read, in one pass that
/// keeps what it decodes for the extraction into `target`, as the module
/// says. `wanted` holds every entry that extraction may read: the selected
/// entries and the members of what they describe. `Ok(None)` means nothing
/// was read, or what was read is let go: the caller reads the members as
/// before.
#[allow(clippy::too_many_arguments)]
pub(super) fn read<'s>(
    snapshot: &'s ArchiveSnapshot,
    wanted: &BTreeSet<EntryId>,
    unread: &[EntryId],
    target: Target<'_>,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    report: &mut dyn FnMut(MembersRead),
) -> Result<Option<Spool<'s>>, ArchiveError> {
    let session = &snapshot.session;
    let (readable, mut found) = readable_members(snapshot, unread);
    let Some(&last) = readable.iter().max() else {
        return Ok(None);
    };
    let members: HashSet<EntryId> = readable.iter().copied().collect();
    let readable_entry = |id: EntryId| {
        snapshot.check_entry(EntryAccess::Extract, id).is_ok()
            && session.extraction_skip(id).is_none()
    };
    // Everything the extraction may read that is stored before the last
    // member, so that it never has to go back. A hard link or copy reads
    // the file it names, which is staged when it is selected; a RAR copy
    // read here would decode its file again.
    let window: Vec<EntryId> = wanted
        .range(..last)
        .copied()
        .filter(|id| !members.contains(id))
        .filter(|&id| {
            snapshot.entry(id).is_some_and(|entry| {
                matches!(entry.kind, EntryKind::File | EntryKind::Symlink)
                    && !matches!(
                        entry.link,
                        Some(EntryLink::HardLink { .. } | EntryLink::Copy { .. })
                    )
            }) && readable_entry(id)
        })
        .collect();
    // A pass of its own decodes, in each solid group with a member, what
    // is stored before the group's last member, and the extraction decodes
    // it again to read anything else of that group: a selected file before
    // the member, which is staged here, one after it, which it reads from
    // where this read stops, or under Apply the member itself. Without
    // such a group the members cost only their own bytes.
    let mut last_of: HashMap<u64, EntryId> = HashMap::new();
    for &id in &readable {
        if let Some(group) = session.solid_group(id) {
            let last = last_of.entry(group).or_insert(id);
            *last = (*last).max(id);
        }
    }
    let passed: HashSet<u64> = snapshot
        .entries
        .iter()
        .filter(|entry| entry.size > 0 && !members.contains(&entry.id))
        .filter_map(|entry| {
            let group = session.solid_group(entry.id)?;
            last_of
                .get(&group)
                .is_some_and(|&last| entry.id < last)
                .then_some(group)
        })
        .collect();
    let reads_members = target.apple_double == AppleDoubleChoice::Apply;
    if !wanted
        .iter()
        .filter(|&&id| (reads_members || !members.contains(&id)) && readable_entry(id))
        .filter_map(|&id| session.solid_group(id))
        .any(|group| passed.contains(&group))
    {
        return Ok(None);
    }
    let Some(stage) = Stage::make(target) else {
        return Ok(None);
    };
    let staging = Staging::new(stage);
    let size = |id: EntryId| snapshot.entry(id).map_or(0, |entry| entry.size);
    let staged_bytes = window
        .iter()
        .chain(&readable)
        .fold(0_u64, |total, &id| total.saturating_add(size(id)));
    if free_space::check_needed(free_space::volume_space(staging.stage.dir()), staged_bytes)
        .is_err()
    {
        return Ok(None);
    }
    let mut stream = begin_stream(snapshot, limits, cancel)?;
    // The extraction's entries too: a RAR decodes, after the members, only
    // what its preflight asked for, and anything else from the start.
    let mut preflight: BTreeSet<EntryId> = wanted
        .iter()
        .copied()
        .filter(|&id| readable_entry(id))
        .collect();
    preflight.extend(&readable);
    if let Err(error) = stream.preflight_entries(&mut preflight.iter().copied()) {
        return given_up(error);
    }
    let checks_data = session.preview_checks_data();
    let total = unread.len() as u64;
    let mut done = found.len() as u64;
    let mut decoded = 0_u64;
    let order: BTreeSet<EntryId> = window.iter().chain(&readable).copied().collect();
    for id in order {
        cancel.check()?;
        // What is decoded on the way is reported as the member it leads to.
        let current = readable.iter().copied().find(|&member| member >= id);
        report(MembersRead {
            done,
            total,
            bytes: decoded,
            current,
        });
        let Ok((name, file)) = staging.create() else {
            return Ok(None);
        };
        let mut step = |at: StreamProgress| {
            decoded = decoded.max(at.bytes_discarded.saturating_add(at.total_bytes_written));
            report(MembersRead {
                done,
                total,
                bytes: decoded,
                current,
            });
        };
        if members.contains(&id) {
            let mut sink = Limited(Vec::new());
            let read = stream.copy_entry(id, &mut sink, &mut step);
            let verified = read.as_ref().ok().map(|read| read.crc32_verified);
            let content = match member_content(read, &sink.0, checks_data, &mut *stream) {
                Ok(content) => content,
                Err(error) => {
                    staging.stage.remove(&name, file);
                    return given_up(error);
                }
            };
            found.push((id, content));
            done += 1;
            let staged = verified.and_then(|verified| {
                let mut copy = &file;
                copy.write_all(&sink.0).ok()?;
                Some(Staged {
                    name: name.clone(),
                    file: file.try_clone().ok()?,
                    size: sink.0.len() as u64,
                    crc32: crc32fast::hash(&sink.0),
                    verified,
                })
            });
            match staged {
                Some(staged) => {
                    staging.files.borrow_mut().insert(id, staged);
                }
                // A member that could not be read is read again where the
                // extraction needs it, and fails there as it did here.
                None => staging.stage.remove(&name, file),
            }
            continue;
        }
        let Ok(volume) = file.try_clone() else {
            staging.stage.remove(&name, file);
            return Ok(None);
        };
        let mut output = &file;
        let mut sink = Hashing {
            inner: SpaceGuard::new(&mut output, volume),
            hasher: crc32fast::Hasher::new(),
        };
        let link = snapshot
            .entry(id)
            .is_some_and(|entry| entry.kind == EntryKind::Symlink);
        let read = if link {
            stream.verify_entry(id, &mut sink, &mut step)
        } else {
            stream.copy_entry(id, &mut sink, &mut step)
        };
        let crc32 = sink.hasher.finalize();
        match read {
            Ok(read) => {
                staging.files.borrow_mut().insert(
                    id,
                    Staged {
                        name,
                        file,
                        size: read.bytes_written,
                        crc32,
                        verified: read.crc32_verified,
                    },
                );
            }
            // The file being written is not staged yet: it goes with the
            // stage only once it is removed here.
            Err(error) => {
                staging.stage.remove(&name, file);
                return given_up(error);
            }
        }
    }
    // As after a pass of its own, what the members hold is kept only once
    // the source is known to be the one listed.
    begin_stream(snapshot, limits, cancel)?.finish()?;
    report(MembersRead {
        done: total,
        total,
        bytes: decoded,
        current: None,
    });
    for (id, content) in found {
        snapshot.remember_apple_double(id, content);
    }
    Ok(Some(Spool {
        stream,
        staging: Rc::new(staging),
        destination: target.destination.to_owned(),
        placement: target.placement,
        apple_double: target.apple_double,
    }))
}

/// End a read that failed with `error`. Cancel, a changed source, a limit
/// and a decoder that needs more memory than it may take end the
/// extraction as they would have in a pass of its own, before anything is
/// written; the rest let that pass read the members and report what it
/// finds.
fn given_up<T>(error: ArchiveError) -> Result<Option<T>, ArchiveError> {
    match error {
        ArchiveError::Cancelled
        | ArchiveError::SourceChanged
        | ArchiveError::LimitExceeded(_)
        | ArchiveError::MemoryNeeded { .. } => Err(error),
        _ => Ok(None),
    }
}

/// The stream an extraction reads after a read that kept its work: the
/// staged entries come from the stage, the rest from the stream, which goes
/// on where the read stopped. Its counts start at zero, as a new stream's.
struct Spooled<'s> {
    inner: ArchiveStream<'s>,
    staging: Rc<Staging>,
    /// The bytes the stream had written when the read ended.
    base: u64,
    /// The bytes served from the stage.
    served: u64,
}

impl Spooled<'_> {
    fn serve(
        &mut self,
        id: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Option<Result<StreamedEntry, ArchiveError>> {
        let staged = self.staging.files.borrow_mut().remove(&id)?;
        let before = self.served;
        let mut written = 0_u64;
        let result = (|| {
            let mut file = staged.file.try_clone()?;
            file.seek(SeekFrom::Start(0))?;
            let crc32 = super::links::copy_written(&mut file, sink, staged.size, |bytes| {
                written = written.saturating_add(bytes);
                progress(StreamProgress {
                    entry_id: id,
                    bytes_discarded: 0,
                    entry_bytes_written: written,
                    total_bytes_written: self.base_total().saturating_add(before + written),
                    entry_size: staged.size,
                });
                Ok(())
            })?;
            if crc32 != staged.crc32 {
                return Err(ArchiveError::Io(format!(
                    "the staged copy of entry {id} changed before it was extracted"
                )));
            }
            Ok(StreamedEntry {
                entry_id: id,
                bytes_written: staged.size,
                crc32_verified: staged.verified,
            })
        })();
        if result.is_ok() {
            self.served = before.saturating_add(staged.size);
        }
        self.staging.discard(staged);
        Some(result)
    }

    /// What the stream wrote since the read ended.
    fn base_total(&self) -> u64 {
        self.inner.totals().bytes_written.saturating_sub(self.base)
    }
}

impl EntryStream for Spooled<'_> {
    fn preflight_entries(
        &mut self,
        entries: &mut dyn Iterator<Item = EntryId>,
    ) -> Result<(), ArchiveError> {
        let staged: HashSet<EntryId> = self.staging.files.borrow().keys().copied().collect();
        self.inner
            .preflight_entries(&mut entries.filter(|id| !staged.contains(id)))
    }

    fn will_read(&mut self, entries: &mut dyn Iterator<Item = EntryId>) {
        let staged: HashSet<EntryId> = self.staging.files.borrow().keys().copied().collect();
        self.inner
            .will_read(&mut entries.filter(|id| !staged.contains(id)));
    }

    fn copy_entry(
        &mut self,
        entry: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        if let Some(result) = self.serve(entry, sink, progress) {
            return result;
        }
        let (base, served) = (self.base, self.served);
        self.inner.copy_entry(entry, sink, &mut |mut value| {
            value.total_bytes_written = value
                .total_bytes_written
                .saturating_sub(base)
                .saturating_add(served);
            progress(value);
        })
    }

    fn verify_entry(
        &mut self,
        entry: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        if let Some(result) = self.serve(entry, sink, progress) {
            return result;
        }
        let (base, served) = (self.base, self.served);
        self.inner.verify_entry(entry, sink, &mut |mut value| {
            value.total_bytes_written = value
                .total_bytes_written
                .saturating_sub(base)
                .saturating_add(served);
            progress(value);
        })
    }

    fn resume_after_entry_error(&mut self) -> bool {
        self.inner.resume_after_entry_error()
    }

    fn totals(&self) -> StreamTotals {
        let totals = self.inner.totals();
        StreamTotals {
            bytes_written: totals
                .bytes_written
                .saturating_sub(self.base)
                .saturating_add(self.served),
            ..totals
        }
    }

    fn download_mark(&self) -> Result<Option<DownloadMark>, ArchiveError> {
        self.inner.download_mark()
    }

    fn finish(self: Box<Self>) -> Result<StreamTotals, ArchiveError> {
        let totals = self.totals();
        self.inner.finish().map(|_| totals)
    }
}

/// How many times a solid stream was started on this thread: a 7z block's
/// decoder or a RAR's decoding thread. A test counts the decodes of one
/// extraction with it.
#[cfg(test)]
pub(in crate::archive) mod decode_passes {
    use std::cell::Cell;

    thread_local! {
        static STARTED: Cell<u64> = const { Cell::new(0) };
    }

    pub(in crate::archive) fn started() {
        STARTED.set(STARTED.get() + 1);
    }

    /// The count so far.
    pub(in crate::archive) fn count() -> u64 {
        STARTED.get()
    }
}

#[cfg(test)]
#[path = "extraction_spool_tests.rs"]
mod tests;
