//! What the tests of the formats that are lists of files share.

use std::collections::{BTreeSet, HashMap};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::archive::registry::{ArchiveProvider, builtin_registry, preview_entry};
use crate::archive::source::{
    BudgetUsage, HostFile, OpenRequest, ReadMeter, ReadSource, TraversalBudget, TraversalLimits,
};
use crate::archive::{
    ArchiveEdits, ArchiveEntry, ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken,
    EntryId, EntryKind, ExtractionLimits, ExtractionOptions, ExtractionReport, ExtractionSelection,
    ExtractionStatus, FilenamePolicy, InputLimits, InputRequest, IntegrityMode, NameChoice,
    NewFolders, Renames, SaveTarget, SavedArchive, SkipReason, StagedFiles, StreamLimits,
    TestOutcome, TestReport, UpdateMode, Utf8Conversions, WorkProgressSink, extract_archive,
    extract_archive_with, plan_extraction, plan_inputs, preview_extraction,
    save_archive_with_progress, test_archive,
};

static NO_UTF8: Utf8Conversions = Utf8Conversions::new();

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// A temporary folder of its own, removed afterwards.
pub(in crate::archive) struct Folder(PathBuf);

impl Folder {
    pub(in crate::archive) fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "arcforge-members-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }

    pub(in crate::archive) fn path(&self) -> &Path {
        &self.0
    }

    pub(in crate::archive) fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(in crate::archive) fn open_with(
    path: &Path,
    limits: &ArchiveLimits,
) -> Result<ArchiveSnapshot, ArchiveError> {
    builtin_registry().open(
        path,
        &FilenamePolicy::default(),
        limits,
        &CancellationToken::new(),
    )
}

/// The snapshot of `bytes` with the folder that holds them.
pub(in crate::archive) fn opened(bytes: &[u8]) -> (Folder, ArchiveSnapshot) {
    let folder = Folder::new();
    let path = folder.write("test", bytes);
    let snapshot = open_with(&path, &ArchiveLimits::default()).unwrap();
    (folder, snapshot)
}

/// Why `bytes` do not open.
pub(in crate::archive) fn refused(bytes: &[u8]) -> ArchiveError {
    let folder = Folder::new();
    let path = folder.write("test", bytes);
    open_with(&path, &ArchiveLimits::default()).unwrap_err()
}

/// [`refused`], and how much was read and decoded until then.
pub(in crate::archive) fn refused_after(bytes: &[u8]) -> (ArchiveError, BudgetUsage) {
    let folder = Folder::new();
    let path = folder.write("test", bytes);
    let (policy, limits) = (FilenamePolicy::default(), ArchiveLimits::default());
    let budget = TraversalBudget::new(TraversalLimits::default(), &CancellationToken::new());
    let request = OpenRequest::new(&policy, &limits, &budget);
    let error = builtin_registry()
        .open_request(&path, &request)
        .unwrap_err();
    (error, budget.usage())
}

pub(in crate::archive) fn names(snapshot: &ArchiveSnapshot) -> Vec<String> {
    snapshot
        .entries
        .iter()
        .map(|entry| entry.name.shown())
        .collect()
}

pub(in crate::archive) fn entry<'a>(snapshot: &'a ArchiveSnapshot, name: &str) -> &'a ArchiveEntry {
    snapshot
        .entries
        .iter()
        .find(|entry| entry.name.shown() == name)
        .unwrap_or_else(|| panic!("{name} is listed: {:?}", names(snapshot)))
}

pub(in crate::archive) fn read(
    snapshot: &ArchiveSnapshot,
    id: EntryId,
) -> Result<Vec<u8>, ArchiveError> {
    preview_entry(
        snapshot,
        id,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .map(|preview| preview.bytes)
}

/// Test of the whole archive.
pub(in crate::archive) fn test(snapshot: &ArchiveSnapshot) -> TestReport {
    test_archive(
        snapshot,
        &Default::default(),
        IntegrityMode::Test,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap()
}

pub(in crate::archive) fn detail(
    snapshot: &ArchiveSnapshot,
    entry: Option<EntryId>,
    label: &str,
) -> Option<String> {
    snapshot
        .session
        .metadata_properties_by(entry, &snapshot.policy)
        .format_details
        .into_iter()
        .find(|detail| detail.label == label)
        .map(|detail| detail.value)
}

/// The error of an extraction that has to keep the names of `snapshot`. One
/// that may change them leaves out what leads out of its folder and writes
/// everything else in it.
pub(in crate::archive) fn extract_refusal(snapshot: &ArchiveSnapshot) -> ArchiveError {
    let folder = Folder::new();
    let above = folder.0.join("above");
    std::fs::create_dir(&above).unwrap();
    let extract = |name: &str, names| {
        extract_archive_with(
            snapshot,
            &ExtractionSelection::All,
            &above.join(name),
            &ExtractionOptions {
                names,
                ..ExtractionOptions::default()
            },
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
    };
    let report = extract("out", NameChoice::Change).unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
    assert!(
        (report.skipped.iter()).all(|output| output.reason == SkipReason::UnsafePath),
        "{report:?}"
    );
    assert_eq!(
        report.outputs.len() + report.skipped.len(),
        snapshot.entries.len(),
        "{report:?}"
    );
    let refusal = extract("strict", NameChoice::Stop).unwrap_err();
    let count = |folder: &Path| std::fs::read_dir(folder).unwrap().count();
    assert_eq!((count(&folder.0), count(&above)), (1, 1), "{report:?}");
    refusal
}

/// What the files of `snapshot` hold, without the damaged ones.
fn contents(snapshot: &ArchiveSnapshot) -> HashMap<EntryId, Vec<u8>> {
    let policy = FilenamePolicy::default();
    let limits = StreamLimits::user_started();
    let mut stream = snapshot
        .session
        .begin_stream(&policy, &limits, &CancellationToken::new())
        .unwrap();
    let mut contents = HashMap::new();
    let files = (snapshot.entries.iter()).filter(|entry| entry.kind == EntryKind::File);
    for entry in files {
        let mut data = Vec::new();
        if stream.copy_entry(entry.id, &mut data, &mut |_| {}).is_ok() {
            contents.insert(entry.id, data);
        } else {
            assert!(stream.resume_after_entry_error());
        }
    }
    contents
}

/// Extracts all of `snapshot`, whose entries `damaged` cannot be read because
/// their data is damaged, and checks that only they are missing.
pub(in crate::archive) fn leaves_out(
    snapshot: &ArchiveSnapshot,
    damaged: &[EntryId],
) -> ExtractionReport {
    let folder = Folder::new();
    let output = folder.path().join("out");
    let report = extract_archive(
        snapshot,
        &ExtractionSelection::All,
        &output,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
    assert!(report.error.is_none() && report.incomplete.is_none());
    let skipped: Vec<_> = report
        .skipped
        .iter()
        .map(|output| (output.entry_id.unwrap(), output.reason))
        // Windows does not let every user create links.
        .filter(|(_, reason)| *reason != SkipReason::LinkNotCreated)
        .collect();
    let expected: Vec<_> = damaged
        .iter()
        .map(|&id| (id, SkipReason::Damaged))
        .collect();
    assert_eq!(skipped, expected, "{:?}", report.warnings);
    assert_eq!(report.unread(), damaged.len() as u64);
    // A text says "2 of 3", and the list has all three.
    let planned = report.entries_planned;
    assert_eq!(report.completed_entries.len() as u64, planned);
    assert_eq!(report.finished(), (planned - damaged.len() as u64, planned));
    let contents = contents(snapshot);
    let mut bytes = 0;
    for entry in &snapshot.entries {
        let path = output.join(&entry.name.display);
        if damaged.contains(&entry.id) && !entry.is_directory {
            assert!(!path.exists(), "{path:?} is damaged");
        } else if entry.kind == EntryKind::File {
            let data = std::fs::read(&path).unwrap();
            assert_eq!(Some(&data), contents.get(&entry.id), "{path:?}");
            bytes += data.len() as u64;
        } else if entry.is_directory {
            assert!(path.is_dir(), "{path:?}");
        }
    }
    assert_eq!(report.bytes_written, bytes);
    assert_eq!(report.crc32_verified, damaged.is_empty());
    if let Some(&first) = damaged.first() {
        let name = snapshot
            .entry(first)
            .unwrap()
            .name
            .display
            .trim_end_matches('/');
        let named = format!("“{name}” is damaged and was left out: ");
        let found = report.warnings.iter().any(|note| note.starts_with(&named));
        assert!(found, "{:?}", report.warnings);
    }
    report
}

/// Extracts all of `snapshot`, where ArcForge does not read the method of the
/// file `unread` (#1070), and checks that only it is missing, that the plan
/// says so before, and that the report says why.
pub(in crate::archive) fn leaves_unread(snapshot: &ArchiveSnapshot, unread: EntryId, reason: &str) {
    let selection = ExtractionSelection::All;
    let (limits, cancel) = (ExtractionLimits::default(), CancellationToken::new());
    let plan = plan_extraction(snapshot, &selection, &limits, &cancel).unwrap();
    let folder = Folder::new();
    let output = folder.path().join("out");
    let report =
        extract_archive(snapshot, &selection, &output, &limits, &cancel, &mut |_| {}).unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
    for skipped in [&plan.skipped, &report.skipped] {
        let [skipped] = &skipped[..] else {
            panic!("{skipped:?}");
        };
        assert_eq!(
            (skipped.entry_id, skipped.reason),
            (Some(unread), SkipReason::NotRead)
        );
    }
    assert!(report.unread() == 1 && !report.is_whole());
    // It is no planned entry, and is one of those that were to be extracted.
    let planned = report.entries_planned;
    assert_eq!(report.finished(), (planned, planned + 1));
    let name = &snapshot.entry(unread).unwrap().name.display;
    let warnings = &report.warnings;
    assert!(
        (warnings.iter()).any(|note| note.contains(name) && note.contains(reason)),
        "{warnings:?}"
    );
    let contents = contents(snapshot);
    for entry in &snapshot.entries {
        let written = std::fs::read(output.join(&entry.name.display)).ok();
        assert_eq!(written.is_none(), entry.id == unread);
        assert_eq!(written.as_ref(), contents.get(&entry.id));
    }
}

/// The list of `snapshot` ends at damage of the archive, and the file `good`
/// is before it (#1066). An extraction writes what the list has. It is a
/// whole one only for files that were chosen one by one.
pub(in crate::archive) fn misses_the_rest(snapshot: &ArchiveSnapshot, good: EntryId) {
    let folder = Folder::new();
    let extract = |name: &str, selection: ExtractionSelection, selected_by_rule: bool| {
        let report = extract_archive_with(
            snapshot,
            &selection,
            &folder.path().join(name),
            &ExtractionOptions {
                selected_by_rule,
                ..ExtractionOptions::default()
            },
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
        report
    };
    let rest = |report: &ExtractionReport| {
        assert!(!report.is_whole(), "{report:?}");
        let damage = report.archive_damage.as_ref().unwrap();
        assert!(damage.starts_with("The archive is damaged"), "{damage}");
        assert!(damage.ends_with('.') && !damage.ends_with(".."), "{damage}");
        assert!(report.warnings.contains(damage), "{:?}", report.warnings);
    };
    let all = extract("all", ExtractionSelection::All, false);
    rest(&all);
    assert!(all.files_written > 0);
    let one = || ExtractionSelection::ExactEntries(vec![good]);
    let chosen = extract("chosen", one(), false);
    assert!(chosen.is_whole(), "{chosen:?}");
    assert_eq!((chosen.files_written, chosen.archive_damage), (1, None));
    rest(&extract("filtered", one(), true));
    let folders = snapshot.entries.iter().filter(|entry| entry.is_directory);
    for entry in folders {
        let name = format!("folder-{}", entry.id);
        let selection = ExtractionSelection::Entries(vec![entry.id]);
        rest(&extract(&name, selection, false));
    }

    let tested = test(snapshot);
    assert_eq!(tested.outcome, TestOutcome::Damaged, "{tested:?}");
    assert!(tested.archive_damage.is_some(), "{tested:?}");
}

/// Extracts all of `snapshot` and checks that it leaves out the files that a
/// test finds damaged, and no others.
pub(in crate::archive) fn leaves_out_what_a_test_finds(
    snapshot: &ArchiveSnapshot,
) -> ExtractionReport {
    let tested = test(snapshot);
    let damaged: Vec<_> = (tested.entries.iter())
        .filter(|entry| entry.verdict.damaged())
        .map(|entry| entry.entry_id)
        .collect();
    assert!(!damaged.is_empty(), "{tested:?}");
    leaves_out(snapshot, &damaged)
}

/// Reads all files of `snapshot`, an archive of `length` bytes with damaged
/// solid data, in one pass. The damaged data must not be read again for each
/// file after it. Returns how many files are damaged.
pub(in crate::archive) fn reads_damage_once(snapshot: &ArchiveSnapshot, length: usize) -> usize {
    let policy = FilenamePolicy::default();
    let limits = StreamLimits::user_started();
    let mut stream = snapshot
        .session
        .begin_stream(&policy, &limits, &CancellationToken::new())
        .unwrap();
    let mut damaged = 0;
    for entry in snapshot.entries.iter().filter(|entry| !entry.is_directory) {
        let result = stream.copy_entry(entry.id, &mut io::sink(), &mut |_| {});
        if let Err(error) = result {
            assert!(
                matches!(error, ArchiveError::InvalidArchive(_)),
                "{error:?}"
            );
            assert!(stream.resume_after_entry_error());
            damaged += 1;
        }
    }
    let read = stream.totals().bytes_read;
    assert!(read <= 3 * length as u64, "{read} bytes of {length}");
    damaged
}

/// Two entries of `snapshot` have one path. A strict extraction refuses
/// them, and any other gives a new name to each that needs one.
pub(in crate::archive) fn repeated_path_is_renamed(snapshot: &ArchiveSnapshot, written: &str) {
    let plan = plan_extraction(
        snapshot,
        &ExtractionSelection::All,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let changed: Vec<&str> = plan.changed_names.iter().map(|n| &*n.written).collect();
    assert_eq!(changed, [written]);
    let strict = ExtractionOptions {
        names: NameChoice::Stop,
        ..ExtractionOptions::default()
    };
    let refused = preview_extraction(
        snapshot,
        &ExtractionSelection::All,
        std::path::Path::new("not-created"),
        &strict,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
    );
    assert!(
        matches!(refused, Err(ArchiveError::PathCollision { .. })),
        "{refused:?}"
    );
}

/// Copy one file to `output`.
pub(in crate::archive) fn copy(
    snapshot: &ArchiveSnapshot,
    id: EntryId,
    limits: &StreamLimits,
    token: &CancellationToken,
    output: &mut dyn io::Write,
) -> Result<(), ArchiveError> {
    let policy = FilenamePolicy::default();
    let mut stream = snapshot.session.begin_stream(&policy, limits, token)?;
    let result = stream.copy_entry(id, output, &mut |_| {}).map(|_| ());
    if result.is_err() {
        assert!(stream.finish().is_err(), "a failed stream does not finish");
    }
    result
}

/// Cancels after some bytes arrived, and counts what comes later.
struct CancelAfter<'a> {
    token: &'a CancellationToken,
    left: usize,
    after: usize,
}

impl io::Write for CancelAfter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.token.is_cancelled() {
            self.after += bytes.len();
        }
        self.left = self.left.saturating_sub(bytes.len());
        if self.left == 0 {
            self.token.cancel();
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Cancel after `first` bytes of a file stops its copy at once.
pub(in crate::archive) fn cancel_inside(snapshot: &ArchiveSnapshot, id: EntryId, first: usize) {
    let token = CancellationToken::new();
    let mut output = CancelAfter {
        token: &token,
        left: first,
        after: 0,
    };
    let error = copy(
        snapshot,
        id,
        &StreamLimits::user_started(),
        &token,
        &mut output,
    )
    .unwrap_err();
    assert!(matches!(error, ArchiveError::Cancelled), "{error:?}");
    assert_eq!(output.after, 0, "nothing is written after Cancel");
}

/// Copies of `original` with single bytes changed at `positions`: each is
/// refused or read within the limits, and nothing panics or runs on. The
/// time limit is for one copy, so that a busy machine does not fail the test.
/// Gives how many of them opened.
pub(in crate::archive) fn change_bytes(
    original: &[u8],
    positions: impl Iterator<Item = usize>,
) -> usize {
    let folder = Folder::new();
    let limits = ArchiveLimits {
        max_preview_bytes: 1 << 20,
        ..ArchiveLimits::default()
    };
    let mut opened = 0;
    for at in positions {
        for mask in [0x01, 0x80, 0xff] {
            let began = Instant::now();
            let mut bytes = original.to_vec();
            bytes[at] ^= mask;
            let path = folder.write("changed", &bytes);
            let Ok(snapshot) = open_with(&path, &limits) else {
                continue;
            };
            opened += 1;
            for entry in &snapshot.entries {
                let _ = preview_entry(&snapshot, entry.id, &limits, &CancellationToken::new());
            }
            let took = began.elapsed();
            assert!(took < Duration::from_secs(30), "{at} {mask:#x}: {took:?}");
        }
    }
    opened
}

/// Every file of the repository's fixtures.
pub(in crate::archive) fn fixture_files() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut folders = vec![
        root.join("tests/fixtures"),
        root.join("research/legacy-archives/fixtures"),
    ];
    let mut files = Vec::new();
    while let Some(folder) = folders.pop() {
        for item in std::fs::read_dir(&folder).unwrap() {
            let path = item.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files
}

/// A format with a weak signature takes no fixture but those that end with
/// one of `extensions`.
pub(in crate::archive) fn not_recognized_in_fixtures(
    provider: &dyn ArchiveProvider,
    extensions: &[&str],
) {
    let mut others = 0;
    for path in fixture_files() {
        let extension = path.extension().and_then(|extension| extension.to_str());
        if extension.is_some_and(|extension| extensions.contains(&extension)) {
            continue;
        }
        let bytes = std::fs::read(&path).unwrap();
        let prefix = &bytes[..bytes.len().min(512)];
        let file = std::fs::File::open(&path).unwrap();
        let source = HostFile::from_open(path.clone(), file, None, true).unwrap();
        let found = provider
            .recognizes_index(
                "file",
                prefix,
                &(Arc::new(source) as Arc<dyn ReadSource>),
                &ReadMeter::default(),
                &ArchiveLimits::default(),
                &CancellationToken::new(),
            )
            .unwrap();
        assert_eq!(found, None, "{}", path.display());
        assert!(!provider.recognizes(prefix), "{}", path.display());
        others += 1;
    }
    assert!(others > 100, "only {others} fixtures");
}

pub(in crate::archive) fn changes_to(snapshot: &ArchiveSnapshot) -> Change<'_> {
    Change {
        snapshot,
        removed: BTreeSet::new(),
        renamed: Renames::new(),
        files: StagedFiles::new(),
        new_folders: NewFolders::new(),
    }
}

/// What one save changes.
pub(in crate::archive) struct Change<'s> {
    snapshot: &'s ArchiveSnapshot,
    pub(in crate::archive) removed: BTreeSet<EntryId>,
    pub(in crate::archive) renamed: Renames,
    pub(in crate::archive) files: StagedFiles,
    pub(in crate::archive) new_folders: NewFolders,
}

impl Change<'_> {
    /// Delete `path`, and what it holds when it is a folder.
    pub(in crate::archive) fn remove(mut self, path: &str) -> Self {
        let id = self
            .snapshot
            .entries
            .iter()
            .find(|entry| entry.name.display == path)
            .unwrap_or_else(|| panic!("{path} is listed"))
            .id;
        self.removed.insert(id);
        if path.ends_with('/') {
            self.removed.extend(
                self.snapshot
                    .entries
                    .iter()
                    .filter(|entry| entry.name.display.starts_with(path))
                    .map(|entry| entry.id),
            );
        }
        self
    }

    /// Give `path` another path, and with a folder all it holds.
    pub(in crate::archive) fn rename(mut self, path: &str, name: &str) -> Self {
        for entry in &self.snapshot.entries {
            let display = &entry.name.display;
            if display == path {
                self.renamed.insert(entry.id, Arc::from(name));
            } else if path.ends_with('/')
                && let Some(rest) = display.strip_prefix(path)
            {
                self.renamed
                    .insert(entry.id, Arc::from(format!("{name}{rest}")));
            }
        }
        self
    }

    pub(in crate::archive) fn folder(mut self, path: &str) -> Self {
        self.new_folders.insert(Arc::from(path));
        self
    }

    /// Put `sources` from disk into the folder `destination`.
    pub(in crate::archive) fn add(mut self, sources: &[PathBuf], destination: &str) -> Self {
        let plan = plan_inputs(
            self.snapshot,
            self.edits(),
            &InputRequest {
                sources,
                destination,
                mode: UpdateMode::AddReplace,
                filter: None,
            },
            &InputLimits::from(&StreamLimits::user_started()),
            &CancellationToken::new(),
        )
        .unwrap();
        plan.stage(&mut self.removed, &mut self.files, &mut self.new_folders);
        self
    }

    pub(in crate::archive) fn edits(&self) -> ArchiveEdits<'_> {
        ArchiveEdits {
            removed: &self.removed,
            renamed: &self.renamed,
            utf8: &NO_UTF8,
            archive_comment: None,
            new_folders: &self.new_folders,
            files: &self.files,
        }
    }

    pub(in crate::archive) fn save_with(
        &self,
        target: SaveTarget<'_>,
        cancel: &CancellationToken,
    ) -> Result<SavedArchive, ArchiveError> {
        save_archive_with_progress(
            self.snapshot,
            self.edits(),
            target,
            &StreamLimits::user_started(),
            cancel,
            &WorkProgressSink::default(),
        )
    }

    pub(in crate::archive) fn save(&self, destination: &Path) -> SavedArchive {
        self.save_with(SaveTarget::NewFile(destination), &CancellationToken::new())
            .unwrap()
    }
}
