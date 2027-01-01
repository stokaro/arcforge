//! Whether a new archive holds exactly what is on disk.
//!
//! The archive is read back through the opened copy of it, every entry with
//! its SHA-256. Each source file is then opened again without following a
//! link, checked to be the file the archive was planned from (identity,
//! size, time and permissions, before and after the read), and its SHA-256
//! compared with the entry of the same path. A folder must hold what went
//! into the archive and nothing else: a link, a filtered file or a file that
//! appeared since keeps the whole folder. A link stored as a link is not
//! compared, so it keeps its folder too.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::files::{
    Item, ItemKind, Kept, Seen, Sha256Digest, Source, children, full_path, kept_by, look,
};
use super::plan::shown;
use super::report::KeptReason;
use super::work::{PostActionWork, Work};
use crate::archive::inputs::{InputAction, InputStamp, StagedInput};
use crate::archive::provider::VerifiedFile;
use crate::archive::registry::builtin_registry;
use crate::archive::stream::StreamFormat;
use crate::archive::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, CreateReport, EntryKind,
    EntryVerdict, FilenamePolicy, InputPlan, IntegrityMode, NewArchiveEncryption, NotOpened,
    OpenProgressSink, StreamLimits, open_archive, open_archive_with_password, test_archive,
};

/// Where each file and folder on disk went in an archive, from the plan it
/// was written from.
#[derive(Clone, Debug, Default)]
pub struct ArchivedInputs {
    items: BTreeMap<PathBuf, Placed>,
}

#[derive(Clone, Debug)]
enum Placed {
    /// Written from disk, under this path in the archive.
    Written {
        path: String,
        input: Box<StagedInput>,
    },
    /// A folder the archive had already.
    Merged { path: String },
    /// Not written, and why, as a clause after its name.
    Left(String),
}

impl ArchivedInputs {
    /// Take the items of `plan`, which the archive was written from.
    pub fn new(plan: &InputPlan) -> Result<Self, ArchiveError> {
        let mut inputs = Self::default();
        inputs.add(plan)?;
        Ok(inputs)
    }

    /// Add the items of another plan that the same save wrote.
    pub fn add(&mut self, plan: &InputPlan) -> Result<(), ArchiveError> {
        for item in &plan.items {
            let Some(source) = &item.source else {
                continue;
            };
            let path = item.path.clone();
            let placed = match (&item.action, item.staged()) {
                // The comparison reads files; a link keeps its folder.
                (InputAction::Add, Some(input)) if input.link.is_some() => {
                    Placed::Left("is a link, which is not compared with the archive".into())
                }
                // A file that changed since is not what was planned, and stays.
                (InputAction::Add | InputAction::Replace { .. }, Some(input)) => Placed::Written {
                    path,
                    input: Box::new(input.unchanging()),
                },
                (InputAction::Merge, _) => Placed::Merged { path },
                (InputAction::Keep { reason }, _) => Placed::Left(format!(
                    "was not written again ({reason}), so the archive was not compared with it"
                )),
                (InputAction::Skip { reason }, _) => Placed::Left(reason.to_string()),
                _ => Placed::Left("was not written".into()),
            };
            self.items.insert(full_path(source)?, placed);
        }
        Ok(())
    }

    /// The one file the plan wrote, when it wrote nothing else.
    fn only_file(&self) -> Option<&str> {
        let mut written = self.items.values().filter_map(|placed| match placed {
            Placed::Written { path, input } => Some((path, input.directory)),
            _ => None,
        });
        match (written.next(), written.next()) {
            (Some((path, false)), None) => Some(path),
            _ => None,
        }
    }
}

/// An archive that was written and published, opened again for reading.
#[derive(Debug)]
pub struct WrittenArchive {
    /// The file that a program opens: the archive, the first one of numbered
    /// parts or RAR volumes, or the last one of a split ZIP.
    path: PathBuf,
    /// Every file of it, as its report lists them; empty when only an open
    /// archive can say.
    files: Vec<PathBuf>,
    /// Published siblings for Reveal. These are not decoder inputs or
    /// additional arguments to a program in a preset.
    #[cfg(target_os = "macos")]
    recovery_volumes: Vec<PathBuf>,
    /// Or why it is not open.
    snapshot: Result<ArchiveSnapshot, NotOpened>,
    /// Whether it was written with a password, and whether that also hides
    /// the names, when the writer said so.
    protected: Option<(bool, bool)>,
    inputs: ArchivedInputs,
    /// What the archive holds, read once, with its files as they were then.
    contents: Option<(Contents, Vec<Source>)>,
}

impl WrittenArchive {
    /// `snapshot` is the opened new archive, as creation and saving return
    /// it, and `inputs` what it was written from.
    pub fn new(snapshot: ArchiveSnapshot, inputs: ArchivedInputs) -> Self {
        Self {
            path: snapshot.path().to_owned(),
            files: Vec::new(),
            #[cfg(target_os = "macos")]
            recovery_volumes: Vec::new(),
            snapshot: Ok(snapshot),
            protected: None,
            inputs,
            contents: None,
        }
    }

    /// An archive that was created with `report` at `planned`, where the
    /// creation was asked for it. One that is not open keeps its inputs.
    pub fn created(
        report: &CreateReport,
        snapshot: Result<ArchiveSnapshot, NotOpened>,
        planned: &Path,
        encryption: Option<&NewArchiveEncryption>,
        inputs: ArchivedInputs,
    ) -> Self {
        let path = report.file_to_open(planned).to_owned();
        Self {
            files: if report.volumes.is_empty() {
                vec![path.clone()]
            } else {
                report.volumes.clone()
            },
            #[cfg(target_os = "macos")]
            recovery_volumes: report.recovery_volumes.clone(),
            path,
            snapshot,
            protected: Some(encryption.map_or((false, false), |encryption| {
                (true, encryption.encrypt_names)
            })),
            inputs,
            contents: None,
        }
    }

    /// Open the new archive at `path`, for an operation that returns no
    /// snapshot of it. One that cannot be opened keeps its inputs.
    pub fn open(path: &Path, inputs: ArchivedInputs, cancel: &CancellationToken) -> Self {
        Self {
            path: path.to_owned(),
            files: Vec::new(),
            #[cfg(target_os = "macos")]
            recovery_volumes: Vec::new(),
            snapshot: open_archive(
                path,
                &FilenamePolicy::default(),
                &ArchiveLimits::user_started(),
                cancel,
            )
            .map_err(NotOpened::from),
            protected: None,
            inputs,
            contents: None,
        }
    }

    /// Open the outputs in the order of the plans. An absent output makes
    /// the remaining reports ambiguous, so no action can use them.
    pub fn open_batch(
        planned: Vec<(PathBuf, ArchivedInputs)>,
        reports: &[CreateReport],
        encryption: Option<&NewArchiveEncryption>,
        cancel: &CancellationToken,
    ) -> Option<Vec<Self>> {
        if planned.len() != reports.len() {
            return None;
        }
        Some(
            planned
                .into_iter()
                .zip(reports)
                .map(|((path, inputs), report)| {
                    Self::open_created(report, &path, encryption, inputs, cancel)
                })
                .collect(),
        )
    }

    /// [`Self::created`] for one archive of a batch, which returns its
    /// reports only: open the archive with the password it was written with.
    pub fn open_created(
        report: &CreateReport,
        planned: &Path,
        encryption: Option<&NewArchiveEncryption>,
        inputs: ArchivedInputs,
        cancel: &CancellationToken,
    ) -> Self {
        let password = encryption.map(|encryption| &encryption.password);
        let path = report.file_to_open(planned);
        let snapshot = if report.volumes.is_empty() {
            open_archive_with_password(
                path,
                &FilenamePolicy::default(),
                &ArchiveLimits::user_started(),
                cancel,
                password,
            )
        } else {
            let progress = OpenProgressSink::default();
            builtin_registry().open_written_set(path, cancel, password, &progress)
        };
        let snapshot = snapshot.map_err(NotOpened::from);
        Self::created(report, snapshot, planned, encryption, inputs)
    }

    /// Whether the user stopped the work before the archive was open again.
    pub(super) fn canceled(&self) -> bool {
        matches!(self.snapshot, Err(NotOpened::Canceled))
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    #[cfg(target_os = "macos")]
    pub(super) fn published_files(&self) -> impl Iterator<Item = &PathBuf> {
        let files = if self.files.is_empty() {
            std::slice::from_ref(&self.path)
        } else {
            self.files.as_slice()
        };
        files.iter().chain(&self.recovery_volumes)
    }

    /// The files of the archive, or none when nothing says which they are.
    pub(super) fn files(&self) -> Vec<PathBuf> {
        match &self.snapshot {
            Ok(snapshot) => snapshot.source_files(),
            Err(_) => self.files.clone(),
        }
    }

    pub(super) fn encrypted(&self) -> bool {
        if let Some((encrypted, _)) = self.protected {
            return encrypted;
        }
        self.snapshot
            .as_ref()
            .is_ok_and(|snapshot| snapshot.entries.iter().any(|entry| entry.encrypted))
    }

    /// Whether its names are secret. One that cannot be opened does not say
    /// so, and its writer may have.
    pub(super) fn hides_names(&self) -> bool {
        if let Some((_, hides_names)) = self.protected {
            return hides_names;
        }
        self.snapshot
            .as_ref()
            .map_or(true, ArchiveSnapshot::names_encrypted)
    }

    pub(super) fn knows(&self, source: &Path) -> bool {
        self.inputs.items.contains_key(source)
    }

    /// Compare the source at `root` with the archive. The result lists its
    /// items as they were read, for the check right before the action.
    pub(super) fn compare(&mut self, root: &Path, work: &mut Work<'_>) -> Result<Source, Kept> {
        self.read_contents(work)?;
        let (contents, _) = self.contents.as_ref().expect("the contents were read");
        let mut source = Source {
            path: root.to_owned(),
            items: Vec::new(),
            mark: None,
        };
        let mut waiting = vec![PathBuf::new()];
        while let Some(within) = waiting.pop() {
            work.check()?;
            let path = if within.as_os_str().is_empty() {
                root.to_owned()
            } else {
                root.join(&within)
            };
            let item = compare_item(&self.inputs, contents, &path, within, work)?;
            if item.is_folder() {
                let names = children(&path).map_err(|error| {
                    Kept::changed(&path, format_args!("cannot be read now: {error}"))
                })?;
                // Reversed, so that the items come in the order of names.
                for name in names.into_iter().rev() {
                    waiting.push(item.within.join(name));
                }
            }
            source.items.push(item);
        }
        // A file that went into the archive and is gone from the folder now:
        // the folder is not the one that was compressed.
        let found: BTreeSet<PathBuf> = source.items.iter().map(|item| item.at(root)).collect();
        let gone = self
            .inputs
            .items
            .range(root.to_owned()..)
            .take_while(|(path, _)| path.starts_with(root))
            .find(|(path, placed)| !matches!(placed, Placed::Left(_)) && !found.contains(*path));
        match gone {
            Some((path, _)) => Err(Kept::changed(path, "is not there any more")),
            None => Ok(source),
        }
    }

    /// Check that the archive on disk still is the one that was compared.
    pub(super) fn check_unchanged(&self, work: &mut Work<'_>) -> Result<(), Kept> {
        let Some((_, files)) = &self.contents else {
            return Err(Kept::new(
                KeptReason::NotVerified,
                "the new archive was not read back",
            ));
        };
        files
            .iter()
            .try_for_each(|file| file.check_unchanged(work))
            .map_err(|kept| match kept.reason {
                KeptReason::Cancelled => kept,
                _ => Kept::new(
                    KeptReason::NotVerified,
                    format!("the new archive is not as it was read: {}", kept.detail),
                ),
            })
    }

    fn read_contents(&mut self, work: &mut Work<'_>) -> Result<(), Kept> {
        if self.contents.is_some() {
            if self.check_unchanged(work).is_ok() {
                return Ok(());
            }
            work.check()?;
            self.contents = None;
        }
        let not_verified = |detail: String| Kept::new(KeptReason::NotVerified, detail);
        let snapshot = self.snapshot.as_ref().map_err(|reason| {
            not_verified(format!("the new archive was not read back: {reason}"))
        })?;
        let files = snapshot
            .source_files()
            .into_iter()
            .map(Source::archive_file)
            .collect::<Result<Vec<_>, _>>()
            .map_err(not_verified)?;
        if files.is_empty() {
            return Err(not_verified(
                "the new archive has no file of its own".into(),
            ));
        }
        let contents = Contents::read(snapshot, self.inputs.only_file(), work)?;
        // The test read the files it opened; these are the same ones.
        for file in &files {
            file.check_unchanged(work)
                .map_err(|kept| match kept.reason {
                    KeptReason::Cancelled => kept,
                    _ => not_verified(kept.detail),
                })?;
        }
        self.contents = Some((contents, files));
        Ok(())
    }
}

/// Compare one file or folder of a source with the archive.
fn compare_item(
    inputs: &ArchivedInputs,
    contents: &Contents,
    path: &Path,
    within: PathBuf,
    work: &mut Work<'_>,
) -> Result<Item, Kept> {
    let incomplete =
        |how: &str| Kept::new(KeptReason::Incomplete, format!("“{}” {how}", shown(path)));
    let (archived, input) = match inputs.items.get(path) {
        Some(Placed::Written { path, input }) => (path, Some(input)),
        Some(Placed::Merged { path }) => (path, None),
        Some(Placed::Left(why)) => return Err(incomplete(why)),
        None => return Err(incomplete("is not in the archive")),
    };
    let seen = look(path).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => Kept::changed(path, "is not there any more"),
        _ => Kept::changed(path, format_args!("cannot be read now: {error}")),
    })?;
    match (seen, input) {
        (Seen::Folder(stamp), input)
            if input
                .is_none_or(|input| input.directory && input.stamp.same_touched_file(stamp)) =>
        {
            if !contents.has_folder(archived) {
                return Err(incomplete("is not in the archive"));
            }
            Ok(Item {
                within,
                stamp,
                kind: ItemKind::Folder,
            })
        }
        (Seen::File(_), Some(input)) if !input.directory => {
            let expected = contents.file(archived).map_err(|why| {
                Kept::new(KeptReason::NotVerified, format!("“{}”: {why}", shown(path)))
            })?;
            let (digest, stamp) = read_input(input, path, work)?;
            if digest != expected {
                return Err(Kept::new(
                    KeptReason::NotVerified,
                    format!("the archive's copy of “{}” differs from it", shown(path)),
                ));
            }
            Ok(Item {
                within,
                stamp,
                kind: ItemKind::File {
                    digest: Some(digest),
                },
            })
        }
        _ => Err(Kept::changed(path, "is another item now")),
    }
}

/// Read a source file with the checks every writer makes, so that it is the
/// file the archive was planned from.
fn read_input(
    input: &StagedInput,
    path: &Path,
    work: &mut Work<'_>,
) -> Result<(Sha256Digest, InputStamp), Kept> {
    let failed = |error| kept_by(error, KeptReason::Changed, path);
    let mut file = VerifiedFile::open(input).map_err(failed)?;
    let stamp = file.stamp();
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 1024 * 1024];
    let mut done = 0;
    loop {
        work.check()?;
        let count = file.read(input, &mut buffer).map_err(failed)?;
        if count == 0 {
            return Ok((hasher.finalize().into(), stamp));
        }
        hasher.update(&buffer[..count]);
        done += count as u64;
        work.comparing(path, done, input.size);
    }
}

/// What an archive holds, by path.
#[derive(Debug, Default)]
struct Contents {
    files: BTreeMap<String, Result<Sha256Digest, String>>,
    folders: BTreeSet<String>,
}

impl Contents {
    /// Read every entry. `only_file` is the path of the one file a
    /// single-file stream was made of, which need not be its stored name.
    fn read(
        snapshot: &ArchiveSnapshot,
        only_file: Option<&str>,
        work: &mut Work<'_>,
    ) -> Result<Self, Kept> {
        let not_verified = |detail: String| Kept::new(KeptReason::NotVerified, detail);
        let cancel = work.cancel();
        let report = test_archive(
            snapshot,
            &BTreeSet::new(),
            IntegrityMode::Sha256,
            &StreamLimits::user_started(),
            cancel,
            &mut |progress| {
                work.report(PostActionWork::ReadingArchive {
                    entries: progress.entries_done,
                    total: progress.entries_total,
                });
            },
        )
        .map_err(|error| match error {
            ArchiveError::Cancelled => Kept::cancelled(),
            error => not_verified(format!("the new archive cannot be read back: {error}")),
        })?;
        if let Some(why) = report
            .archive_damage
            .clone()
            .or_else(|| report.stopped.clone())
            .or_else(|| snapshot.session.unlisted_part())
        {
            return Err(not_verified(format!("the new archive is damaged: {why}")));
        }
        let mut contents = Self::default();
        for entry in &snapshot.entries {
            let path = entry.name.display.trim_end_matches('/');
            if entry.kind == EntryKind::Directory {
                contents.add_folders(path, true);
            } else {
                contents.add_folders(path, false);
                contents.add_file(path.to_owned(), Err("it was not read back".into()));
            }
        }
        for tested in report.entries {
            let Some(entry) = snapshot.entry(tested.entry_id) else {
                continue;
            };
            let digest = match (&tested.verdict, tested.sha256.as_deref()) {
                // The digest is of everything that was read, so it also
                // settles an entry whose format records no checksum.
                (EntryVerdict::Verified { .. } | EntryVerdict::Unsupported { .. }, Some(text)) => {
                    parse_digest(text).ok_or_else(|| "it has no checksum".to_owned())
                }
                (verdict, _) => Err(format!(
                    "the archive's copy failed its check: {}",
                    verdict.reason().unwrap_or_else(|| "it was not read".into())
                )),
            };
            let path = entry.name.display.trim_end_matches('/');
            if let Some(slot) = contents.files.get_mut(path)
                && slot.as_ref().err().is_none_or(|why| why != DUPLICATE)
            {
                *slot = digest;
            }
        }
        let stream = StreamFormat::ALL
            .iter()
            .any(|format| format.id() == snapshot.capabilities().format.id);
        if stream
            && let Some(path) = only_file
            && contents.files.len() == 1
            && let Some((_, digest)) = contents.files.pop_first()
        {
            contents.files.insert(path.to_owned(), digest);
        }
        Ok(contents)
    }

    fn add_file(&mut self, path: String, digest: Result<Sha256Digest, String>) {
        match self.files.entry(path) {
            Entry::Vacant(slot) => {
                slot.insert(digest);
            }
            Entry::Occupied(mut slot) => {
                *slot.get_mut() = Err(DUPLICATE.into());
            }
        }
    }

    /// Add the folders above `path`, and `path` itself when it is one.
    fn add_folders(&mut self, path: &str, itself: bool) {
        if itself {
            self.folders.insert(path.to_owned());
        }
        for (at, _) in path.match_indices('/') {
            if !self.folders.contains(&path[..at]) {
                self.folders.insert(path[..at].to_owned());
            }
        }
    }

    fn has_folder(&self, path: &str) -> bool {
        self.folders.contains(path.trim_end_matches('/'))
    }

    fn file(&self, path: &str) -> Result<Sha256Digest, String> {
        match self.files.get(path) {
            Some(digest) => digest.clone(),
            None => Err("it is not in the archive".into()),
        }
    }
}

const DUPLICATE: &str = "the archive has several items with its name";

fn parse_digest(text: &str) -> Option<Sha256Digest> {
    let mut digest = [0; 32];
    if text.len() != 64 || !text.is_ascii() {
        return None;
    }
    for (index, byte) in digest.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(digest)
}
