//! Running the manifest: every reference fixture through every operation
//! its provider offers, every negative case through the operation that
//! must refuse it, and every write through an independent reader.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::archive::rar::RarWriteOptions;
use crate::archive::sevenz::SevenZipWriteOptions;
use crate::archive::stream::{StreamFormat, StreamWriteOptions};
use crate::archive::tar::{TarVariant, TarWriteOptions};
use crate::archive::wim::WimWriteOptions;
use crate::archive::{
    AppleDoubleChoice, AppleDoubleResult, AppleDoubleSkip, ArchiveCapability, ArchiveEdits,
    ArchiveEntry, ArchiveError, ArchiveLimits, ArchivePassword, ArchiveSnapshot, CancellationToken,
    CreateFormat, CreateOptions, EntryKind, EntryLink, ExtractionLimits, ExtractionOptions,
    ExtractionReport, ExtractionSelection, FilenamePolicy, InputLimits, IntegrityMode,
    InventoryError, NO_STAGED_FILES, NameChoice, NewArchiveEncryption, Renames, SaveTarget,
    SkipReason, StreamLimits, Utf8Conversions, archive_properties, clock, create_archive_encrypted,
    diagnose_open, entry_properties, export_entry, extract_archive_with, message_files,
    open_archive_with_password, plan_new_archive_inputs, preview_entry, save_archive, scan_entries,
    test_archive, write_archive_inventory,
};

use crate::archive::support::inputs::case_definition;

use super::manifest::{
    EntryPoint, ExpectedEntry, Fixture, Manifest, Negative, Write, sha256, source_bytes,
};
use super::mutate::{Mutation, apply};
use super::readers::{Attempt, ReadEntry, read_with, tree};
use super::report::{Case, Outcome, ReaderOutcome};

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// A private folder per case, removed when the case ends.
pub(super) struct Scratch(PathBuf);

impl Scratch {
    pub fn new(label: &str) -> Self {
        let clean: String = label
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .take(40)
            .collect();
        let path = std::env::temp_dir().join(format!(
            "arcforge-conformance-{}-{}-{clean}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    pub fn root(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The kind of a typed error, as its JSON names it.
pub(super) fn kind(error: &ArchiveError) -> String {
    serde_json::to_value(error).unwrap()["kind"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn password(text: Option<&str>) -> Option<ArchivePassword> {
    text.map(|text| ArchivePassword::new(text.to_owned()).expect("a password is not empty"))
}

fn open(
    path: &Path,
    fixture: &Fixture,
    password: Option<&ArchivePassword>,
    cancel: &CancellationToken,
) -> Result<ArchiveSnapshot, ArchiveError> {
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::user_started();
    match fixture.entry_point {
        EntryPoint::Explicit => {
            use crate::archive::{OpenRequest, TraversalBudget, TraversalLimits, builtin_registry};
            let budget = TraversalBudget::new(TraversalLimits::default(), cancel);
            let mut request = OpenRequest::new(&policy, &limits, &budget);
            request.password = password;
            request.open_as = Some(&fixture.format);
            builtin_registry().open_request(path, &request)
        }
        EntryPoint::Open => open_archive_with_password(path, &policy, &limits, cancel, password),
        EntryPoint::Scan => scan_entries(path, &policy, &limits, cancel),
    }
}

fn entry_kind(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::File => "file",
        EntryKind::Directory => "directory",
        EntryKind::Symlink => "symlink",
        EntryKind::Special => "special",
    }
}

fn entry_path(display: &str) -> String {
    display.trim_end_matches('/').to_owned()
}

fn as_read(entry: &ExpectedEntry) -> ReadEntry {
    ReadEntry {
        path: entry.path.clone(),
        kind: entry.kind.clone(),
        size: entry.size.filter(|_| entry.is_file()),
        sha256: entry.sha256.clone(),
    }
}

/// Compare what a reader found with what was expected: files by size and
/// hash, links by path, folders explicitly or implied by a path inside
/// them, as readers differ on storing folder records. No path may come
/// twice: an extraction keeps only one of the two, and which one depends
/// on the reader.
pub(super) fn compare_tree(expected: &[ReadEntry], found: &[ReadEntry]) -> Vec<String> {
    fn by_kind<'a>(entries: &'a [ReadEntry], kind: &str) -> BTreeMap<&'a str, &'a ReadEntry> {
        entries
            .iter()
            .filter(|entry| entry.kind == kind)
            .map(|entry| (entry.path.as_str(), entry))
            .collect()
    }
    fn implied(entries: &[ReadEntry]) -> BTreeSet<String> {
        let mut folders = BTreeSet::new();
        for entry in entries {
            let mut path = entry.path.as_str();
            while let Some((parent, _)) = path.rsplit_once('/') {
                folders.insert(parent.to_owned());
                path = parent;
            }
        }
        folders
    }
    let mut problems = Vec::new();
    let mut times: BTreeMap<&str, (&str, usize)> = BTreeMap::new();
    for entry in found {
        times.entry(&entry.path).or_insert((&entry.kind, 0)).1 += 1;
    }
    for (path, (kind, count)) in times {
        if count > 1 {
            problems.push(format!("{kind} {path} is there {count} times"));
        }
    }
    for kind in ["file", "symlink", "special"] {
        let (want, got) = (by_kind(expected, kind), by_kind(found, kind));
        for (path, entry) in &want {
            match got.get(path) {
                None => problems.push(format!("{kind} {path} is missing")),
                Some(found)
                    if kind == "file"
                        && (found.sha256 != entry.sha256
                            || found.size.zip(entry.size).is_some_and(|(a, b)| a != b)) =>
                {
                    problems.push(format!(
                        "{path}: {:?} bytes with SHA-256 {:?}, expected {:?} with {:?}",
                        found.size, found.sha256, entry.size, entry.sha256
                    ));
                }
                Some(_) => {}
            }
        }
        for path in got.keys().filter(|path| !want.contains_key(*path)) {
            problems.push(format!("unexpected {kind} {path}"));
        }
    }
    let (want, got) = (by_kind(expected, "directory"), by_kind(found, "directory"));
    let (want_implied, got_implied) = (implied(expected), implied(found));
    for path in want.keys() {
        if !got.contains_key(path) && !got_implied.contains(*path) {
            problems.push(format!("folder {path} is missing"));
        }
    }
    for path in got.keys() {
        if !want.contains_key(path) && !want_implied.contains(*path) {
            problems.push(format!("unexpected folder {path}"));
        }
    }
    problems
}

/// The cases one run produces.
pub(super) struct Run<'a> {
    pub manifest: &'a Manifest,
    /// The manifest as JSON, to hash each entry a case runs.
    pub raw: serde_json::Value,
    pub cases: Vec<Case>,
}

/// The SHA-256 of what defines the case with this ID in `section`.
fn case_sha256(raw: &serde_json::Value, section: &str, id: &str) -> String {
    let entry = raw[section]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["id"] == id)
        .unwrap_or_else(|| panic!("{section} has no {id}"));
    sha256(case_definition(raw, entry).as_bytes())
}

struct CaseFields<'a> {
    id: String,
    provider: &'a str,
    format: &'a str,
    operation: &'a str,
    category: Option<&'a str>,
    fixture: Option<&'a Fixture>,
    input_sha256: Option<String>,
    case_sha256: String,
    assertion: Option<&'static str>,
    independent_reader: Option<ReaderOutcome>,
    problems: Vec<String>,
}

impl Run<'_> {
    pub fn new(manifest: &Manifest) -> Run<'_> {
        Run {
            manifest,
            raw: serde_json::from_str(&super::manifest::manifest_text()).unwrap(),
            cases: Vec::new(),
        }
    }

    fn record(&mut self, fields: CaseFields<'_>) {
        self.cases.push(Case {
            id: fields.id,
            provider: fields.provider.to_owned(),
            format: fields.format.to_owned(),
            operation: fields.operation.to_owned(),
            category: fields.category.map(str::to_owned),
            fixture: fields.fixture.map(|fixture| fixture.source.clone()),
            input_sha256: fields.input_sha256,
            creator: fields.fixture.map(|fixture| fixture.creator.label()),
            case_sha256: fields.case_sha256,
            assertion: fields.assertion,
            independent_reader: fields.independent_reader,
            outcome: if fields.problems.is_empty() {
                Outcome::Passed
            } else {
                Outcome::Failed
            },
            problems: fields.problems,
        });
    }

    /// Every operation the fixture's provider offers, each its own case.
    pub fn positive(&mut self, fixture: &Fixture) {
        let scratch = Scratch::new(&fixture.id);
        let bytes = self.manifest.bytes(fixture);
        let input = sha256(&bytes);
        let case_sha256 = case_sha256(&self.raw, "fixtures", &fixture.id);
        let mut results: Vec<(&'static str, Option<&'static str>, Vec<String>)> = Vec::new();
        let mut fail = |operation: &'static str, problems: Vec<String>| {
            results.push((operation, None, problems));
        };
        if input != fixture.input_sha256 {
            fail(
                "detect",
                vec![format!(
                    "the fixture's bytes have SHA-256 {input}, the manifest says {}",
                    fixture.input_sha256
                )],
            );
        } else if let Some(problem) = write_sidecars(fixture, &scratch) {
            fail("detect", vec![problem]);
        } else {
            let path = scratch.path(&fixture.name);
            fs::write(&path, &bytes).unwrap();
            for (operation, assertion, problems) in operations(fixture, &path, &scratch) {
                results.push((operation, assertion, problems));
            }
            // Nothing above may change the source.
            if sha256(&fs::read(&path).unwrap()) != input {
                results.push(("test", None, vec!["the source changed".into()]));
            }
        }
        for (operation, suffix, problems) in results {
            let id = match suffix {
                Some(suffix) => format!("{}/{operation}/{suffix}", fixture.id),
                None => format!("{}/{operation}", fixture.id),
            };
            // An extraction is checked as raw bytes, and separately as a
            // transform where the fixture has one.
            let assertion = match (operation, suffix) {
                ("raw_extract", None) => Some("raw"),
                (_, suffix) => suffix,
            };
            if let Some(existing) = self.cases.iter_mut().find(|case| case.id == id) {
                existing.problems.extend(problems);
                if !existing.problems.is_empty() {
                    existing.outcome = Outcome::Failed;
                }
                continue;
            }
            self.record(CaseFields {
                id,
                provider: &fixture.provider,
                format: &fixture.format,
                operation,
                category: None,
                fixture: Some(fixture),
                input_sha256: Some(input.clone()),
                case_sha256: case_sha256.clone(),
                assertion,
                independent_reader: None,
                problems,
            });
        }
    }

    /// A negative case must stop at its operation with its typed result,
    /// leave the source as it was and write nothing outside its folder.
    pub fn negative(&mut self, case: &Negative) {
        let fixture = self.manifest.fixture(&case.from);
        let scratch = Scratch::new(&case.id);
        let base = match &case.source {
            Some(source) => source_bytes(source),
            None => self.manifest.bytes(fixture),
        };
        let bytes = apply(&case.id, base, &case.mutation);
        let input = sha256(&bytes);
        let name = case.name.as_ref().unwrap_or(&fixture.name);
        let path = scratch.path(name);
        fs::write(&path, &bytes).unwrap();
        // A case with its own source has no sidecars.
        let mut problems: Vec<String> = case
            .source
            .is_none()
            .then(|| write_sidecars(fixture, &scratch))
            .flatten()
            .into_iter()
            .collect();
        let output = scratch.path("out");
        problems.extend(negative_problems(case, fixture, &path, &output));
        if sha256(&fs::read(&path).unwrap()) != input {
            problems.push("the source changed".into());
        }
        let mut inputs = vec![name.as_str()];
        if case.source.is_none() {
            inputs.extend(fixture.sidecars.iter().map(|s| s.name.as_str()));
        }
        problems.extend(escapes(&scratch, &inputs));
        let case_sha256 = case_sha256(&self.raw, "negative", &case.id);
        self.record(CaseFields {
            id: case.id.clone(),
            provider: &fixture.provider,
            format: &fixture.format,
            operation: &case.expect.operation,
            category: Some(&case.category),
            fixture: Some(fixture),
            input_sha256: Some(input),
            case_sha256,
            assertion: None,
            independent_reader: None,
            problems,
        });
        // A case with its own reference file names that one.
        if let (Some(source), Some(case)) = (&case.source, self.cases.last_mut()) {
            case.fixture = Some(source.clone());
            case.creator = None;
        }
    }

    /// A write, read back by ArcForge and by an independent reader.
    pub fn write(&mut self, write: &Write) {
        let scratch = Scratch::new(&write.id);
        let (output, expected, mut problems, fixture) = match write.operation.as_str() {
            "create" => {
                let (output, expected, problems) = self.create(write, &scratch);
                (output, expected, problems, None)
            }
            "rewrite" => {
                let fixture = self.manifest.fixture(
                    write
                        .fixture
                        .as_deref()
                        .expect("a rewrite names its fixture"),
                );
                let (output, expected, problems) = self.rewrite(fixture, &scratch);
                (output, expected, problems, Some(fixture))
            }
            other => panic!("{}: unknown write operation {other}", write.id),
        };
        let reader = match &output {
            Some(output) => {
                let reader_scratch = scratch.path("reader");
                fs::create_dir(&reader_scratch).unwrap();
                let password = write
                    .password
                    .as_deref()
                    .or_else(|| fixture.and_then(|fixture| fixture.password.as_deref()));
                let attempt = read_with(&write.readers, output, password, &reader_scratch);
                let outcome = reader_outcome(attempt, &expected, write.format.as_str());
                if outcome.outcome == "failed" {
                    problems.push(format!("{}: {}", outcome.name, outcome.reason));
                }
                Some(outcome)
            }
            None => None,
        };
        let case_sha256 = case_sha256(&self.raw, "writes", &write.id);
        self.record(CaseFields {
            id: write.id.clone(),
            provider: &write.provider,
            format: &write.format,
            operation: &write.operation,
            category: None,
            fixture,
            input_sha256: fixture.map(|fixture| fixture.input_sha256.clone()),
            case_sha256,
            assertion: None,
            independent_reader: reader,
            problems,
        });
    }

    /// Create an archive from the manifest's inputs.
    fn create(
        &self,
        write: &Write,
        scratch: &Scratch,
    ) -> (Option<PathBuf>, Vec<ReadEntry>, Vec<String>) {
        let spec = write.create.as_ref().expect("a create names its writer");
        let stream_format = |id: &str| {
            StreamFormat::ALL
                .into_iter()
                .find(|format| format.id() == id)
                .unwrap_or_else(|| panic!("{}: no stream format {id}", write.id))
        };
        let stream_options = |id: &str| {
            let format = stream_format(id);
            StreamWriteOptions {
                format,
                level: format.default_level().expect("the stream is written"),
            }
        };
        let format = match spec.writer.as_str() {
            "zip" => CreateFormat::Zip,
            "cab" => CreateFormat::Cab,
            "wim" => CreateFormat::Wim(WimWriteOptions::default()),
            "7z" => CreateFormat::SevenZip(SevenZipWriteOptions::default()),
            "rar" => CreateFormat::Rar(RarWriteOptions::default()),
            "stream" => CreateFormat::Stream(stream_options(spec.stream.as_deref().unwrap())),
            "tar" => CreateFormat::Tar(TarWriteOptions {
                variant: match spec.variant.as_deref() {
                    Some("ustar") => TarVariant::Ustar,
                    Some("pax") => TarVariant::Pax,
                    Some("gnu") => TarVariant::Gnu,
                    other => panic!("{}: no TAR variant {other:?}", write.id),
                },
                compression: spec.stream.as_deref().map(stream_options),
            }),
            other => panic!("{}: unknown writer {other}", write.id),
        };
        let cabinet = matches!(format, CreateFormat::Cab);
        let inputs = &self.manifest.inputs;
        let root = scratch.path("input");
        let (source, expected) = if spec.writer == "stream" {
            let file = root.join(&inputs.single.path);
            let text = inputs.single.text.clone().unwrap_or_default();
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, &text).unwrap();
            let expected = vec![ReadEntry {
                path: String::new(),
                kind: "file".into(),
                size: Some(text.len() as u64),
                sha256: Some(sha256(text.as_bytes())),
            }];
            (file, expected)
        } else {
            let folder = root.join(&inputs.folder);
            fs::create_dir_all(&folder).unwrap();
            for item in &inputs.tree {
                let path = folder.join(&item.path);
                if item.directory {
                    // CAB stores parent paths with each file. Only create
                    // the directories that a file needs in this case.
                    if !cabinet {
                        fs::create_dir_all(&path).unwrap();
                    }
                } else {
                    let text = item.text.as_deref().unwrap_or_default();
                    fs::create_dir_all(path.parent().unwrap()).unwrap();
                    fs::write(&path, text).unwrap();
                }
            }
            (folder, tree(&root))
        };
        let cancel = CancellationToken::new();
        let limits = StreamLimits::user_started();
        let mut problems = Vec::new();
        let planned = match plan_new_archive_inputs(
            std::slice::from_ref(&source),
            &InputLimits::from(&limits),
            &cancel,
        ) {
            Ok(planned) => planned,
            Err(error) => return (None, expected, vec![format!("planning: {error}")]),
        };
        let destination = scratch.path(&format!("created.{}", format.extension()));
        let options = CreateOptions {
            format,
            ..CreateOptions::default()
        };
        let encryption = password(write.password.as_deref()).map(|password| NewArchiveEncryption {
            password,
            encrypt_names: false,
        });
        match create_archive_encrypted(
            &planned,
            &destination,
            &options,
            encryption.as_ref(),
            &limits,
            &cancel,
            &mut |_| {},
        ) {
            Ok(created) => {
                if created.snapshot.capabilities().format.id != write.format {
                    problems.push(format!(
                        "ArcForge reopened it as {}",
                        created.snapshot.capabilities().format.id
                    ));
                }
                let expected_listing;
                let listed = if cabinet {
                    // ArcForge lists the file records. The independent
                    // reader's extraction also has their implicit folders.
                    expected_listing = expected
                        .iter()
                        .filter(|entry| entry.kind == "file")
                        .cloned()
                        .collect::<Vec<_>>();
                    &expected_listing
                } else {
                    &expected
                };
                problems.extend(read_back(
                    &created.snapshot,
                    listed,
                    spec.writer == "stream",
                ));
                (Some(destination), expected, problems)
            }
            Err(error) => (None, expected, vec![format!("create: {error}")]),
        }
    }

    /// Rename the fixture's first file and delete its last one, then save
    /// the result as a new file.
    fn rewrite(
        &self,
        fixture: &Fixture,
        scratch: &Scratch,
    ) -> (Option<PathBuf>, Vec<ReadEntry>, Vec<String>) {
        let bytes = self.manifest.bytes(fixture);
        let path = scratch.path(&fixture.name);
        fs::write(&path, &bytes).unwrap();
        let cancel = CancellationToken::new();
        let key = password(fixture.password.as_deref());
        let snapshot = match open(&path, fixture, key.as_ref(), &cancel) {
            Ok(snapshot) => snapshot,
            Err(error) => return (None, Vec::new(), vec![format!("open: {error}")]),
        };
        let files: Vec<&ExpectedEntry> = fixture
            .entries
            .iter()
            .filter(|entry| entry.is_file())
            .collect();
        let first = files.first().expect("a rewrite fixture has a file");
        let renamed_to = match first.path.rsplit_once('/') {
            Some((folder, name)) => format!("{folder}/renamed {name}"),
            None => format!("renamed {}", first.path),
        };
        let removed: BTreeSet<u64> = files
            .last()
            .filter(|last| files.len() > 1 && last.id != first.id)
            .map(|last| last.id)
            .into_iter()
            .collect();
        let renames = Renames::from([(first.id, Arc::<str>::from(renamed_to.as_str()))]);
        let saved_path = scratch.path(&format!("saved-{}", fixture.name));
        let mut expected: Vec<ReadEntry> = fixture
            .entries
            .iter()
            .filter(|entry| !removed.contains(&entry.id))
            .map(as_read)
            .collect();
        for entry in &mut expected {
            if entry.path == first.path {
                entry.path.clone_from(&renamed_to);
            }
        }
        let conversions = Utf8Conversions::new();
        let result = save_archive(
            &snapshot,
            ArchiveEdits {
                removed: &removed,
                renamed: &renames,
                utf8: &conversions,
                archive_comment: None,
                new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
                files: &NO_STAGED_FILES,
            },
            SaveTarget::NewFile(&saved_path),
            &StreamLimits::user_started(),
            &cancel,
        );
        let mut problems = Vec::new();
        if sha256(&fs::read(&path).unwrap()) != fixture.input_sha256 {
            problems.push("the save changed the source".into());
        }
        match result {
            Ok(saved) => {
                problems.extend(read_back(&saved.snapshot, &expected, false));
                (Some(saved_path), expected, problems)
            }
            Err(error) => {
                problems.push(format!("save: {error}"));
                (None, expected, problems)
            }
        }
    }
}

/// ArcForge's own reading of a written archive: its listing, and every
/// file's hash through the Hash operation.
fn read_back(snapshot: &ArchiveSnapshot, expected: &[ReadEntry], stream: bool) -> Vec<String> {
    let cancel = CancellationToken::new();
    let hashes = match test_archive(
        snapshot,
        &BTreeSet::new(),
        IntegrityMode::Sha256,
        &StreamLimits::user_started(),
        &cancel,
        &mut |_| {},
    ) {
        Ok(report) => report,
        Err(error) => return vec![format!("ArcForge could not hash it: {error}")],
    };
    let found: Vec<ReadEntry> = snapshot
        .entries
        .iter()
        .map(|entry| {
            let sha256 = hashes
                .entries
                .iter()
                .find(|tested| tested.entry_id == entry.id)
                .and_then(|tested| tested.sha256.clone());
            let file = entry.kind == EntryKind::File;
            ReadEntry {
                path: if stream {
                    String::new()
                } else {
                    entry_path(&entry.name.display)
                },
                kind: entry_kind(entry.kind).into(),
                size: entry.container.size.filter(|_| file),
                sha256: if file { sha256 } else { None },
            }
        })
        .collect();
    compare_tree(expected, &found)
        .into_iter()
        .map(|problem| format!("ArcForge read back: {problem}"))
        .collect()
}

fn reader_outcome(attempt: Attempt, expected: &[ReadEntry], format: &str) -> ReaderOutcome {
    match attempt {
        Attempt::Read(reading) => {
            let mut found = reading.entries;
            if format_is_stream(format) {
                for entry in &mut found {
                    entry.path.clear();
                }
            }
            let problems = compare_tree(expected, &found);
            ReaderOutcome {
                name: reading.name,
                version: reading.version,
                outcome: if problems.is_empty() {
                    "passed"
                } else {
                    "failed"
                },
                reason: problems.join("; "),
            }
        }
        Attempt::Refused {
            name,
            version,
            reason,
        } => ReaderOutcome {
            name,
            version,
            outcome: "failed",
            reason,
        },
        Attempt::Unavailable(reason) => ReaderOutcome {
            name: String::new(),
            version: String::new(),
            outcome: "unavailable",
            reason,
        },
    }
}

fn format_is_stream(format: &str) -> bool {
    StreamFormat::ALL.iter().any(|stream| stream.id() == format)
}

/// Run every positive operation on the fixture at `path`.
fn operations(
    fixture: &Fixture,
    path: &Path,
    scratch: &Scratch,
) -> Vec<(&'static str, Option<&'static str>, Vec<String>)> {
    let mut results = Vec::new();
    let cancel = CancellationToken::new();
    let key = password(fixture.password.as_deref());

    // Cancellation before the open reads nothing and fails as canceled.
    let canceled = CancellationToken::new();
    canceled.cancel();
    let mut detect = Vec::new();
    match open(path, fixture, key.as_ref(), &canceled) {
        Err(ArchiveError::Cancelled) => {}
        other => detect.push(format!(
            "an open canceled before it starts gave {:?}",
            other.map(|_| "an archive")
        )),
    }
    let snapshot = match open(path, fixture, key.as_ref(), &cancel) {
        Ok(snapshot) => snapshot,
        Err(error) => {
            detect.push(format!("open: {error}"));
            results.push(("detect", None, detect));
            return results;
        }
    };
    let capabilities = snapshot.capabilities();
    if capabilities.format.id != fixture.format || capabilities.provider != fixture.provider {
        detect.push(format!(
            "opened as {} by {}, expected {} by {}",
            capabilities.format.id, capabilities.provider, fixture.format, fixture.provider
        ));
    }
    if fixture.entry_point == EntryPoint::Open {
        results.push(("detect", None, detect));
    } else if !detect.is_empty() {
        results.push(("list", None, detect));
    }

    // List: every record, in order, with its ID, path, kind and size.
    // A size the format does not record, such as a stream's, is unknown
    // rather than wrong; a recorded one must match.
    let mut list = Vec::new();
    let found: Vec<(u64, String, &'static str)> = snapshot
        .entries
        .iter()
        .map(|entry| {
            (
                entry.id,
                entry_path(&entry.name.display),
                entry_kind(entry.kind),
            )
        })
        .collect();
    let wanted: Vec<(u64, String, &'static str)> = fixture
        .entries
        .iter()
        .map(|entry| {
            let kind = match entry.kind.as_str() {
                "file" => "file",
                "directory" => "directory",
                "symlink" => "symlink",
                _ => "special",
            };
            (entry.id, entry.path.clone(), kind)
        })
        .collect();
    if found != wanted {
        list.push(format!("listed {found:?}, expected {wanted:?}"));
    }
    // A hard link has the size of no data of its own; its reader gives the
    // file's.
    let is_link = |id: u64| {
        snapshot
            .entry(id)
            .is_some_and(|listed| matches!(listed.link, Some(EntryLink::HardLink { .. })))
    };
    for entry in fixture.entries.iter().filter(|entry| entry.is_file()) {
        let recorded = snapshot
            .entry(entry.id)
            .and_then(|listed| listed.container.size);
        let wanted = if is_link(entry.id) {
            Some(0)
        } else {
            entry.size
        };
        if let Some(size) = recorded
            && Some(size) != wanted
        {
            list.push(format!("{} is listed with {size} bytes", entry.path));
        }
    }
    results.push(("list", None, list));

    // Metadata: the totals, each entry's properties and the inventory.
    let mut metadata = Vec::new();
    match archive_properties(&snapshot, &BTreeSet::new(), &BTreeSet::new(), &cancel) {
        Ok(properties) => {
            let files = fixture
                .entries
                .iter()
                .filter(|entry| entry.is_file())
                .count() as u64;
            if properties.archive.files != files {
                metadata.push(format!(
                    "Info counts {} files, expected {files}",
                    properties.archive.files
                ));
            }
            let bytes: u64 = fixture
                .entries
                .iter()
                .filter(|entry| !is_link(entry.id))
                .filter_map(|entry| entry.size)
                .sum();
            if properties.archive.unknown_sizes == 0 && properties.archive.original_bytes != bytes {
                metadata.push(format!(
                    "Info totals {} bytes, expected {bytes}",
                    properties.archive.original_bytes
                ));
            }
            if properties.format != fixture.format {
                metadata.push(format!("Info names the format {}", properties.format));
            }
        }
        Err(error) => metadata.push(format!("Info: {error}")),
    }
    for entry in &snapshot.entries {
        let properties = entry_properties(&snapshot, entry);
        if properties.id != entry.id {
            metadata.push(format!("entry {} reports ID {}", entry.id, properties.id));
        }
    }
    let mut inventory = Vec::new();
    let view_revision = match write_archive_inventory(
        &snapshot,
        &ArchiveLimits::user_started(),
        &cancel,
        &mut inventory,
    ) {
        Ok(()) => {
            let value: serde_json::Value = serde_json::from_slice(&inventory).unwrap();
            let listed = value["entries"].as_array().map_or(0, Vec::len);
            if listed != snapshot.entries.len() {
                metadata.push(format!("the inventory lists {listed} entries"));
            }
            value["view_revision"].as_str().map(str::to_owned)
        }
        // A scanned listing has no directory to check its metadata
        // against, so it has no inventory and no export by view.
        Err(InventoryError::Archive(ArchiveError::Unsupported(_)))
            if fixture.entry_point == EntryPoint::Scan =>
        {
            None
        }
        Err(error) => {
            metadata.push(format!("inventory: {error}"));
            None
        }
    };
    results.push(("metadata", None, metadata));

    // Read stream: Preview of each file within the preview limit, and Hash
    // of every file.
    let mut read = Vec::new();
    let preview_limits = ArchiveLimits::user_started();
    if capabilities.supports(ArchiveCapability::Preview) {
        for entry in fixture.entries.iter().filter(|entry| entry.is_file()) {
            if entry.size.unwrap_or(0) > preview_limits.max_preview_bytes {
                continue;
            }
            match preview_entry(&snapshot, entry.id, &preview_limits, &cancel) {
                Ok(preview) => {
                    let digest = sha256(&preview.bytes);
                    if Some(&digest) != entry.sha256.as_ref() {
                        read.push(format!("preview of {} has SHA-256 {digest}", entry.path));
                    }
                }
                Err(error) => read.push(format!("preview of {}: {error}", entry.path)),
            }
        }
    }
    if capabilities.supports(ArchiveCapability::Hash) {
        match test_archive(
            &snapshot,
            &BTreeSet::new(),
            IntegrityMode::Sha256,
            &StreamLimits::user_started(),
            &cancel,
            &mut |_| {},
        ) {
            Ok(report) => {
                for entry in fixture.entries.iter().filter(|entry| entry.is_file()) {
                    let hashed = report
                        .entries
                        .iter()
                        .find(|tested| tested.entry_id == entry.id)
                        .and_then(|tested| tested.sha256.as_ref());
                    if hashed != entry.sha256.as_ref() {
                        read.push(format!("Hash of {} gave {hashed:?}", entry.path));
                    }
                }
            }
            Err(error) => read.push(format!("Hash: {error}")),
        }
    }
    results.push(("read_stream", None, read));

    // Raw extract: every member written as its bytes. AppleDouble members
    // are kept as `._` files, so their bytes are checked too.
    let mut raw = Vec::new();
    let destination = scratch.path("raw");
    let canceled_destination = scratch.path("canceled");
    match extract(
        &snapshot,
        &canceled_destination,
        AppleDoubleChoice::Keep,
        None,
        &canceled,
    ) {
        Err(ArchiveError::Cancelled) if !canceled_destination.exists() => {}
        other => raw.push(format!(
            "an extraction canceled before it starts gave {:?} and left {}",
            other.map(|report| report.status),
            if canceled_destination.exists() {
                "its destination"
            } else {
                "nothing"
            }
        )),
    }
    match extract(
        &snapshot,
        &destination,
        AppleDoubleChoice::Keep,
        None,
        &cancel,
    ) {
        Ok(_) => {
            let expected: Vec<ReadEntry> = fixture
                .entries
                .iter()
                .filter(|entry| !fixture.unwritten.iter().any(|item| item.path == entry.path))
                .map(as_read)
                .collect();
            raw.extend(compare_tree(&expected, &tree(&destination)));
        }
        Err(error) => raw.push(format!("extract: {error}")),
    }
    // Export: one entry at a new file name, through the inventory's view.
    if let Some(view_revision) = view_revision {
        for entry in fixture.entries.iter().filter(|entry| entry.is_file()) {
            let target = scratch.path(&format!("export-{}", entry.id));
            let mut warnings = Vec::new();
            match export_entry(
                &snapshot,
                entry.id,
                &view_revision,
                &target,
                &StreamLimits::user_started(),
                &cancel,
                &mut warnings,
            ) {
                Ok(streamed) if streamed.entry_id == entry.id => {
                    let digest = sha256(&fs::read(&target).unwrap());
                    if Some(&digest) != entry.sha256.as_ref() {
                        raw.push(format!("export of {} has SHA-256 {digest}", entry.path));
                    }
                }
                Ok(streamed) => raw.push(format!(
                    "export of {} reported entry {}",
                    entry.path, streamed.entry_id
                )),
                Err(error) => raw.push(format!("export of {}: {error}", entry.path)),
            }
        }
    }
    results.push(("raw_extract", None, raw));
    if let Some(transformed) = &fixture.transformed {
        let problems = transformed_problems(fixture, transformed, &snapshot, scratch);
        results.push(("raw_extract", Some("transformed"), problems));
    }

    // Test only when the format advertises an independent check.
    let offers_test =
        crate::archive::support::format_record(&fixture.format).is_some_and(|record| {
            record
                .status(crate::archive::support::SupportOperation::Test)
                .offered()
        });
    if !offers_test {
        return results;
    }
    let mut test = Vec::new();
    match test_archive(
        &snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits::user_started(),
        &cancel,
        &mut |_| {},
    ) {
        Ok(report) => {
            let outcome = serde_json::to_value(report.outcome).unwrap();
            if outcome != fixture.test.as_str() {
                test.push(format!("test outcome {outcome}, expected {}", fixture.test));
            }
        }
        Err(error) => test.push(format!("test: {error}")),
    }
    results.push(("test", None, test));
    results
}

fn extract(
    snapshot: &ArchiveSnapshot,
    destination: &Path,
    apple_double: AppleDoubleChoice,
    max_entry_bytes: Option<u64>,
    cancel: &CancellationToken,
) -> Result<ExtractionReport, ArchiveError> {
    extract_named(
        snapshot,
        destination,
        (apple_double, NameChoice::Change),
        max_entry_bytes,
        cancel,
    )
}

fn extract_named(
    snapshot: &ArchiveSnapshot,
    destination: &Path,
    (apple_double, names): (AppleDoubleChoice, NameChoice),
    max_entry_bytes: Option<u64>,
    cancel: &CancellationToken,
) -> Result<ExtractionReport, ArchiveError> {
    let mut limits = ExtractionLimits::default();
    if let Some(bytes) = max_entry_bytes {
        limits.stream.max_entry_bytes = bytes;
    }
    let report = extract_archive_with(
        snapshot,
        &ExtractionSelection::All,
        destination,
        &ExtractionOptions {
            apple_double,
            names,
            ..ExtractionOptions::default()
        },
        &limits,
        cancel,
        &mut |_| {},
    )?;
    match report.error.as_ref().or(report.damage.as_deref()) {
        Some(error) => Err(error.clone()),
        None => Ok(report),
    }
}

/// The reference uses 32-bit uncompressed DIBs with a 40-byte header
/// and no palette. Both the original and the BMP are exported. Their
/// independent digests are checked separately in the raw extraction.
fn bitmap_problems(
    transformed: &super::manifest::Transformed,
    snapshot: &ArchiveSnapshot,
    scratch: &Scratch,
) -> Vec<String> {
    let destination = scratch.path("transformed");
    if let Err(error) = extract(
        snapshot,
        &destination,
        AppleDoubleChoice::Keep,
        None,
        &CancellationToken::new(),
    ) {
        return vec![format!("extract: {error}")];
    }
    let mut problems = Vec::new();
    let listed = |path: &str| snapshot.entries.iter().find(|e| e.name.display == path);
    for member in &transformed.members {
        let (Some(raw), Some(bmp)) = (listed(&member.member), listed(&member.describes)) else {
            problems.push(format!("missing bitmap pair for {}", member.member));
            continue;
        };
        let (Ok(dib), Ok(file)) = (
            fs::read(destination.join(&member.member)),
            fs::read(destination.join(&member.describes)),
        ) else {
            problems.push(format!("missing bitmap export for {}", member.member));
            continue;
        };
        let mut header = b"BM".to_vec();
        header.extend(u32::try_from(file.len()).unwrap().to_le_bytes());
        header.extend([0; 4]);
        header.extend(54u32.to_le_bytes());
        if file.strip_prefix(header.as_slice()) != Some(dib.as_slice()) {
            problems.push(format!(
                "wrong bitmap header or payload for {}",
                member.member
            ));
        }
        let details = entry_properties(snapshot, bmp).format_details;
        let source = format!("Entry {} at byte {}", raw.id, raw.local_header_offset);
        if !details
            .iter()
            .any(|d| d.label == "Original resource" && d.value == source)
            || !details.iter().any(|d| {
                d.label == "Transformation" && d.value == "BMP file header plus original bitmap"
            })
        {
            problems.push(format!(
                "missing bitmap provenance for {}",
                member.describes
            ));
        }
    }
    problems
}

/// The ordinary extract and export checks already compare the original
/// and decoded files against independent bytes. Check that the selected
/// decoded entry points back to the right line or enclosing section.
fn decoded_problems(
    transformed: &super::manifest::Transformed,
    snapshot: &ArchiveSnapshot,
) -> Vec<String> {
    let mut problems = Vec::new();
    let listed = |name: &str| snapshot.entries.iter().find(|e| e.name.display == name);
    for pair in &transformed.members {
        let (Some(raw), Some(view)) = (listed(&pair.member), listed(&pair.describes)) else {
            problems.push(format!("missing view or source for {}", pair.describes));
            continue;
        };
        let details = entry_properties(snapshot, view).format_details;
        let field = |key| {
            details
                .iter()
                .find(|d| d.label == key)
                .map(|d| d.value.as_str())
        };
        let matches = if transformed.kind == "intel_hex_data" {
            let record = raw.id + 1;
            field("Transformation") == Some("Decoded hexadecimal data in address order")
                && field("Source records").is_some_and(|ids| {
                    ids.split(", ").any(|ids| {
                        // One line, or "1-16".
                        let (first, last) = ids.split_once('-').unwrap_or((ids, ids));
                        let line = |text: &str| text.parse::<u64>().ok();
                        line(first)
                            .zip(line(last))
                            .is_some_and(|(first, last)| (first..=last).contains(&record))
                    })
                })
                && field("Address") == Some("0x00000000 through 0x00000014")
        } else {
            field("Transformation") == Some("LZMA decoded section")
                && field("Source offset").and_then(|s| s.parse().ok())
                    == Some(raw.local_header_offset)
                && field("Offset after decoding")
                    == Some(if pair.describes.ends_with("/Data.bin") {
                        "4"
                    } else {
                        "0"
                    })
        };
        if !matches {
            problems.push(format!(
                "{} does not trace back to {}",
                pair.describes, pair.member
            ));
        }
    }
    problems
}

/// An export gives each message the file that an independent reader checked,
/// and its report names the folder that the file was built from.
fn mail_problems(
    transformed: &super::manifest::Transformed,
    snapshot: &ArchiveSnapshot,
    scratch: &Scratch,
) -> Vec<String> {
    let cancel = CancellationToken::new();
    let destination = scratch.path("messages");
    fs::create_dir(&destination).unwrap();
    let limits = ExtractionLimits::default();
    let report = match message_files(snapshot, &ExtractionSelection::All, &cancel)
        .and_then(|files| files.write_into(&destination, &limits, &cancel, &mut |_| {}))
    {
        Ok(report) => report,
        Err(error) => return vec![format!("export of messages: {error}")],
    };
    let mut problems = Vec::new();
    if let Some(error) = &report.error {
        problems.push(format!("export of messages: {error}"));
    }
    for pair in &transformed.members {
        let file = report.files.iter().find(|file| file.path == pair.describes);
        let folder = snapshot
            .entries
            .iter()
            .find(|entry| entry.name.display == pair.member);
        match (file, folder) {
            (Some(file), Some(folder)) if file.entry_id == folder.id => {}
            _ => problems.push(format!(
                "{} is not reported as built from {}",
                pair.describes, pair.member
            )),
        }
        let expected = pair.sha256.as_deref().expect("a mail file has a digest");
        match fs::read(destination.join(&pair.describes)).map(|bytes| sha256(&bytes)) {
            Ok(digest) if digest == expected => {}
            found => problems.push(format!("{} has SHA-256 {found:?}", pair.describes)),
        }
    }
    problems
}

/// AppleDouble is checked by what it produced and where that came
/// from, never by the member's hash: the `._` member must not be written,
/// the item it describes must keep its own bytes, and the report must name
/// the member, by its listing ID and path, and the item it went to.
fn transformed_problems(
    fixture: &Fixture,
    transformed: &super::manifest::Transformed,
    snapshot: &ArchiveSnapshot,
    scratch: &Scratch,
) -> Vec<String> {
    let mut problems = Vec::new();
    if matches!(transformed.kind.as_str(), "intel_hex_data" | "lzma_section") {
        return decoded_problems(transformed, snapshot);
    }
    if transformed.kind == "resource_bitmap" {
        return bitmap_problems(transformed, snapshot, scratch);
    }
    if transformed.kind == "mail_message" {
        return mail_problems(transformed, snapshot, scratch);
    }
    if transformed.kind != "apple_double_metadata" {
        return vec![format!("unknown transform {}", transformed.kind)];
    }
    let choice = if AppleDoubleChoice::Apply.is_available() {
        AppleDoubleChoice::Apply
    } else {
        AppleDoubleChoice::Skip
    };
    let destination = scratch.path("transformed");
    let report = match extract(
        snapshot,
        &destination,
        choice,
        None,
        &CancellationToken::new(),
    ) {
        Ok(report) => report,
        Err(error) => return vec![format!("extract: {error}")],
    };
    for member in &transformed.members {
        let listed = fixture
            .entries
            .iter()
            .find(|entry| entry.path == member.member)
            .unwrap_or_else(|| panic!("{}: no member {}", fixture.id, member.member));
        // Structure: no `._` file, and the described item as it was.
        if destination.join(&member.member).exists() {
            problems.push(format!("{} was written as a file", member.member));
        }
        let described = destination.join(&member.describes);
        if !member.describes.is_empty() && !described.exists() {
            problems.push(format!("{} is missing", member.describes));
        }
        if let Some(item) = fixture
            .entries
            .iter()
            .find(|entry| entry.path == member.describes && entry.is_file())
        {
            let digest = sha256(&fs::read(&described).unwrap_or_default());
            if Some(&digest) != item.sha256.as_ref() {
                problems.push(format!("{} lost its own bytes", member.describes));
            }
        }
        let described_link = fixture
            .entries
            .iter()
            .any(|entry| entry.path == member.describes && entry.kind == "symlink");
        // Provenance: the report names the member and the item.
        let outcome = report
            .apple_double
            .iter()
            .find(|outcome| outcome.entry_id == listed.id);
        match outcome {
            None => problems.push(format!("the report does not name {}", member.member)),
            Some(outcome) => {
                if entry_path(&outcome.path) != member.member {
                    problems.push(format!(
                        "the report names entry {} as {}",
                        listed.id, outcome.path
                    ));
                }
                if entry_path(&outcome.describes) != member.describes {
                    problems.push(format!(
                        "the report says {} describes {:?}",
                        member.member, outcome.describes
                    ));
                }
                match (&outcome.result, choice) {
                    // Each item of metadata is accounted for: applied, or
                    // named with the reason it was not.
                    (
                        AppleDoubleResult::Applied {
                            applied,
                            not_applied,
                        },
                        AppleDoubleChoice::Apply,
                    ) if !applied.is_empty() || !not_applied.is_empty() => {}
                    (AppleDoubleResult::Skipped { .. }, AppleDoubleChoice::Skip) => {}
                    // A link cannot hold the metadata: only its target can.
                    (
                        AppleDoubleResult::Skipped {
                            reason: AppleDoubleSkip::NotAFileOrFolder,
                        },
                        AppleDoubleChoice::Apply,
                    ) if described_link => {}
                    (result, _) => problems.push(format!(
                        "{} came out as {result:?} with {choice:?}",
                        member.member
                    )),
                }
            }
        }
    }
    problems
}

fn negative_problems(
    case: &Negative,
    fixture: &Fixture,
    path: &Path,
    output: &Path,
) -> Vec<String> {
    let expect = &case.expect;
    let cancel = CancellationToken::new();
    let key = password(case.password.as_deref().or(fixture.password.as_deref()));
    let wanted = |error: &ArchiveError, problems: &mut Vec<String>| match &expect.error {
        Some(kind_wanted) if kind(error) == *kind_wanted => {}
        Some(kind_wanted) => {
            problems.push(format!("{error} ({}), expected {kind_wanted}", kind(error)))
        }
        None => problems.push(format!("{error} ({})", kind(error))),
    };
    let mut problems = Vec::new();
    let opens_at = matches!(expect.operation.as_str(), "detect" | "list");
    let snapshot = match open(path, fixture, key.as_ref(), &cancel) {
        Ok(snapshot) => snapshot,
        Err(error) => {
            if opens_at {
                wanted(&error, &mut problems);
                let diagnosis = serde_json::to_value(diagnose_open(path, &error)).unwrap();
                let diagnosed = diagnosis["kind"].as_str().unwrap_or_default();
                if expect.diagnosis.as_deref() != Some(diagnosed) {
                    problems.push(format!(
                        "diagnosed as {diagnosed}, expected {:?}",
                        expect.diagnosis
                    ));
                }
            } else {
                problems.push(format!("the open failed first: {error} ({})", kind(&error)));
            }
            return problems;
        }
    };
    if let Some(listed) = expect.listed
        && snapshot.entries.len() != listed
    {
        problems.push(format!(
            "{} entries listed, expected {listed}",
            snapshot.entries.len()
        ));
    }
    let must_fail = |path: &str| expect.fails.iter().any(|fails| fails == path);
    for name in &expect.fails {
        if !snapshot
            .entries
            .iter()
            .any(|entry| entry_path(&entry.name.display) == *name)
        {
            problems.push(format!("{name}, which must fail, is not listed"));
        }
    }
    if opens_at {
        if !expect.contained {
            problems.push("the archive opened".into());
        }
        return problems;
    }
    match expect.operation.as_str() {
        "read_stream" => {
            // The named files fail with the typed error, and every other
            // one still reads as the fixture's bytes.
            for entry in snapshot
                .entries
                .iter()
                .filter(|entry| entry.kind == EntryKind::File)
            {
                let path = entry_path(&entry.name.display);
                let read =
                    preview_entry(&snapshot, entry.id, &ArchiveLimits::user_started(), &cancel);
                match (read, must_fail(&path)) {
                    (Err(error), true) => wanted(&error, &mut problems),
                    (Err(error), false) => {
                        problems.push(format!("{path} must still read: {error}"));
                    }
                    (Ok(_), true) => problems.push(format!("{path} was read")),
                    (Ok(preview), false) => {
                        let digest = sha256(&preview.bytes);
                        let listed = fixture.entries.iter().find(|item| item.path == path);
                        match listed {
                            Some(item)
                                if (item.sha256.as_ref() == Some(&digest))
                                    != expect.changed.contains(&path) => {}
                            Some(_) => problems.push(format!("{path} previewed other bytes")),
                            None => problems.push(format!("{path} is not in the fixture")),
                        }
                    }
                }
            }
        }
        // Two outputs with one name, or a path out of the destination: a
        // strict extraction refuses them and writes nothing. Any other gives
        // one of the two a new name, and leaves the path out.
        "raw_extract"
            if matches!(
                expect.error.as_deref(),
                Some("path_collision" | "unsafe_entry_path")
            ) =>
        {
            let unsafe_path = expect.error.as_deref() == Some("unsafe_entry_path");
            let extract = |names| {
                extract_named(
                    &snapshot,
                    output,
                    (AppleDoubleChoice::Keep, names),
                    case.max_entry_bytes,
                    &cancel,
                )
            };
            match extract(NameChoice::Stop) {
                Ok(report) => problems.push(format!("the extraction ended {:?}", report.status)),
                Err(error) => wanted(&error, &mut problems),
            }
            if output.exists() {
                problems.push("the refused extraction wrote something".into());
            }
            match extract(NameChoice::Change) {
                Ok(report) if unsafe_path => {
                    if !report
                        .skipped
                        .iter()
                        .any(|output| output.reason == SkipReason::UnsafePath)
                    {
                        problems.push("the extraction reports no path that it left out".into());
                    }
                }
                Ok(report) if report.changed_names.is_empty() => {
                    problems.push("the extraction reports no new name".into());
                }
                Err(error) if Some(&*kind(&error)) == expect.error.as_deref() => {
                    problems.push(format!("{error}, although names may change"));
                }
                // The change to the fixture can also damage its data.
                Ok(_) | Err(_) => {}
            }
        }
        "raw_extract" => match extract(
            &snapshot,
            output,
            AppleDoubleChoice::Keep,
            case.max_entry_bytes,
            &cancel,
        ) {
            Ok(_) if expect.contained => {
                let bytes_of = |written: &str, name: &str| {
                    let item = fixture.entries.iter().find(|entry| entry.path == name);
                    let mut item = as_read(
                        item.unwrap_or_else(|| panic!("{}: the fixture has no {name}", case.id)),
                    );
                    item.path = written.to_owned();
                    item
                };
                let folders = fixture.entries.iter().filter(|entry| !entry.is_file());
                let expected: Vec<ReadEntry> = folders
                    .map(as_read)
                    .chain(
                        expect
                            .written
                            .iter()
                            .map(|(path, name)| bytes_of(path, name)),
                    )
                    .collect();
                problems.extend(compare_tree(&expected, &tree(output)));
            }
            Ok(report) => problems.push(format!("the extraction ended {:?}", report.status)),
            Err(error) if expect.contained => problems.push(format!("extract: {error}")),
            Err(error) => wanted(&error, &mut problems),
        },
        "test" => match test_archive(
            &snapshot,
            &BTreeSet::new(),
            IntegrityMode::Test,
            &StreamLimits::user_started(),
            &cancel,
            &mut |_| {},
        ) {
            Ok(report) => {
                let outcome = serde_json::to_value(report.outcome).unwrap();
                match &expect.test {
                    Some(test) if outcome == test.as_str() => {}
                    _ => problems.push(format!("the test ended {outcome}")),
                }
                // The damage is in the named files; with none named, it is
                // after the last one.
                for tested in &report.entries {
                    let path = entry_path(&tested.name);
                    match (tested.verdict.damaged(), must_fail(&path)) {
                        (true, false) => problems.push(format!(
                            "{path} must still pass: {}",
                            tested.verdict.reason().unwrap_or_default()
                        )),
                        (false, true) => problems.push(format!("{path} passed its test")),
                        _ => {}
                    }
                }
                if expect.fails.is_empty() && report.archive_damage.is_none() {
                    problems.push("no damage to the archive itself was reported".into());
                }
            }
            Err(error) => wanted(&error, &mut problems),
        },
        other => panic!("{}: no negative runner for {other}", case.id),
    }
    // A name the format stores must never place a file outside the output.
    for entry in &snapshot.entries {
        if let Some(outside) = escaped(output, &entry.name.display)
            && outside.exists()
        {
            problems.push(format!(
                "{} was written outside the destination",
                outside.display()
            ));
        }
    }
    problems
}

/// Where a stored name would land if it were followed lexically, when that
/// is outside `root`.
fn escaped(root: &Path, name: &str) -> Option<PathBuf> {
    let mut path = root.to_path_buf();
    let mut depth = 0_i64;
    let mut outside = false;
    for part in Path::new(name).components() {
        match part {
            Component::ParentDir => {
                depth -= 1;
                path.pop();
            }
            Component::Normal(part) => {
                depth += 1;
                path.push(part);
            }
            Component::RootDir | Component::Prefix(_) => return Some(PathBuf::from(name)),
            Component::CurDir => {}
        }
        outside |= depth < 0;
    }
    outside.then_some(path)
}

/// Write the files `fixture` names beside it. A sidecar whose bytes differ
/// from the manifest is the case's problem.
fn write_sidecars(fixture: &Fixture, scratch: &Scratch) -> Option<String> {
    for sidecar in &fixture.sidecars {
        let bytes = source_bytes(&sidecar.source);
        let digest = sha256(&bytes);
        if digest != sidecar.sha256 {
            return Some(format!(
                "the sidecar {} has SHA-256 {digest}, the manifest says {}",
                sidecar.name, sidecar.sha256
            ));
        }
        fs::write(scratch.path(&sidecar.name), &bytes).unwrap();
    }
    None
}

/// Anything in the case's folder besides its input files and the
/// extraction output escaped it.
fn escapes(scratch: &Scratch, inputs: &[&str]) -> Vec<String> {
    fs::read_dir(scratch.root())
        .unwrap()
        .map(|item| item.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| !inputs.contains(&name.as_str()) && name != "out")
        .map(|name| format!("{name} appeared beside the destination"))
        .collect()
}

/// Extract `fixture` with its metadata, and compare the time of each file and
/// folder with the one that the list shows. Returns how many had a time.
pub(super) fn restored_times(manifest: &Manifest, fixture: &Fixture) -> Result<usize, String> {
    let scratch = Scratch::new(&fixture.id);
    let path = scratch.path(&fixture.name);
    fs::write(&path, manifest.bytes(fixture)).unwrap();
    write_sidecars(fixture, &scratch).map_or(Ok(()), Err)?;
    let cancel = CancellationToken::new();
    let secret = password(fixture.password.as_deref());
    let snapshot =
        open(&path, fixture, secret.as_ref(), &cancel).map_err(|error| error.to_string())?;
    let shown = |entry: &ArchiveEntry| {
        let time = entry.modified_time;
        let local = || time.dos_seconds.and_then(clock::from_local);
        time.utc_seconds.or_else(local)
    };
    if !snapshot.entries.iter().any(|entry| shown(entry).is_some()) {
        return Ok(0);
    }
    let output = scratch.path("times");
    let options = ExtractionOptions {
        preserve_metadata: true,
        apple_double: AppleDoubleChoice::Keep,
        ..ExtractionOptions::default()
    };
    let limits = ExtractionLimits::default();
    let all = ExtractionSelection::All;
    let report = extract_archive_with(
        &snapshot,
        &all,
        &output,
        &options,
        &limits,
        &cancel,
        &mut |_| {},
    )
    .map_err(|error| error.to_string())?;
    let mut compared = 0;
    // The last entry with a path is the one that is there.
    let entries: BTreeMap<_, _> = (snapshot.entries.iter())
        .filter(|entry| matches!(entry.kind, EntryKind::File | EntryKind::Directory))
        .map(|entry| (entry_path(&entry.name.display), entry))
        .collect();
    for (name, entry) in entries {
        let Some(seconds) = shown(entry) else {
            continue;
        };
        let written = output.join(&name);
        let Ok(metadata) = fs::symlink_metadata(&written) else {
            continue;
        };
        let modified = metadata.modified().unwrap();
        let found = match modified.duration_since(std::time::UNIX_EPOCH) {
            Ok(since) => since.as_secs() as i64,
            Err(before) => -(before.duration().as_secs() as i64),
        };
        if found != seconds {
            return Err(format!(
                "{name} is of {found}, and the list says {seconds}: {:?}",
                report.warnings
            ));
        }
        compared += 1;
    }
    Ok(compared)
}

/// Open and test a copy of `fixture` with a few changed bytes, as `seed` says. The
/// answer does not matter, only that there is one.
pub(super) fn read_changed(manifest: &Manifest, fixture: &Fixture, seed: u64) {
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut random = |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as usize % below.max(1)
    };
    let mut bytes = manifest.bytes(fixture);
    // Lengths and counts are near the start or the end of most files.
    let length = bytes.len();
    for _ in 0..1 + random(3) {
        let at = match random(4) {
            0 => random(length.min(64)),
            1 => random(length.min(1024)),
            2 => length - 1 - random(length.min(256)),
            _ => random(length),
        };
        let field = &mut bytes[at..length.min(at + [1, 1, 2, 4, 8][random(5)])];
        match random(5) {
            0 => field.fill(0),
            1 => field.fill(0xff),
            2 => field[0] = field[0].wrapping_add(1),
            3 => field[0] = field[0].wrapping_sub(1),
            _ => field.iter_mut().for_each(|byte| *byte = random(256) as u8),
        }
    }
    if random(8) == 0 {
        bytes.truncate(random(length));
    }
    // With the right checksums the change gets further.
    if random(2) == 0
        && let Some(kind) = match fixture.format.as_str() {
            "7z" | "deb" | "lha" | "arj" | "wim" => Some(fixture.format.clone()),
            "rar" => Some("rar5".to_owned()),
            format if format.starts_with("tar") => Some("tar".to_owned()),
            _ => None,
        }
    {
        let sealed =
            std::panic::catch_unwind(|| apply("", bytes.clone(), &[Mutation::Reseal(kind)]));
        bytes = sealed.unwrap_or(bytes);
    }
    let scratch = Scratch::new(&fixture.id);
    let path = scratch.path(&fixture.name);
    fs::write(&path, bytes).unwrap();
    let _ = write_sidecars(fixture, &scratch);
    let cancel = CancellationToken::new();
    let secret = password(fixture.password.as_deref());
    let limits = StreamLimits {
        operation_timeout: std::time::Duration::from_secs(10),
        max_total_bytes: 64 << 20,
        ..StreamLimits::user_started()
    };
    let policy = FilenamePolicy::default();
    let usual = open_archive_with_password(
        &path,
        &policy,
        &ArchiveLimits::default(),
        &cancel,
        secret.as_ref(),
    );
    for snapshot in [usual, open(&path, fixture, secret.as_ref(), &cancel)]
        .into_iter()
        .flatten()
    {
        let _ = test_archive(
            &snapshot,
            &BTreeSet::new(),
            IntegrityMode::Test,
            &limits,
            &cancel,
            &mut |_| {},
        );
    }
}

/// What another program does to an archive while it is read.
#[cfg(unix)]
#[derive(Clone, Copy, Debug)]
pub(super) enum Change {
    /// Other bytes in the same place, and as many.
    Written,
    Cut,
    Removed,
    /// Another file with its name.
    Replaced,
}

/// When it happens.
#[cfg(unix)]
#[derive(Clone, Copy, Debug)]
pub(super) enum During {
    Open,
    Test,
    Extract,
    Messages,
    Preview,
    PrivateCopy,
    Save,
    Convert,
}

#[cfg(unix)]
impl Change {
    fn apply(self, path: &Path) {
        use std::os::unix::fs::FileExt as _;
        let bytes = fs::read(path).unwrap();
        let other: Vec<u8> = bytes.iter().map(|byte| byte ^ 0x5a).collect();
        match self {
            Self::Written => {
                let file = fs::File::options().write(true).open(path).unwrap();
                file.write_all_at(&other, 0).unwrap();
            }
            Self::Cut => {
                let file = fs::File::options().write(true).open(path).unwrap();
                file.set_len(bytes.len() as u64 / 3).unwrap();
            }
            Self::Removed => fs::remove_file(path).unwrap(),
            Self::Replaced => {
                let beside = path.with_extension("other");
                fs::write(&beside, other).unwrap();
                fs::rename(beside, path).unwrap();
            }
        }
    }
}

/// Read `fixture` while `change` happens to its file, or to the first one beside it.
/// Returns what the user is told when that is not that the archive changed.
#[cfg(unix)]
pub(super) fn read_while(
    (manifest, fixture): (&Manifest, &Fixture),
    beside: bool,
    change: Change,
    during: During,
) -> Result<(), String> {
    use crate::archive::{
        ConversionConsent, ConversionFormat, ConversionOptions, OpenProgressSink, OpenRequest,
        TraversalBudget, TraversalLimits, WorkProgressSink, builtin_registry, convert_archive,
        prepare_entry_preview_range, preview_entry_payload, save_archive_with_progress,
        scan_entries_with_progress,
    };
    use std::sync::atomic::AtomicBool;
    let scratch = Scratch::new(&fixture.id);
    let path = scratch.path(&fixture.name);
    fs::write(&path, manifest.bytes(fixture)).unwrap();
    write_sidecars(fixture, &scratch).map_or(Ok(()), Err)?;
    let victim = match fixture.sidecars.first().filter(|_| beside) {
        Some(sidecar) => scratch.path(&sidecar.name),
        None => path.clone(),
    };
    // The clock of some file systems has long steps.
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(1000);
    let file = fs::File::options().write(true).open(&victim).unwrap();
    file.set_modified(old).unwrap();
    drop(file);
    let cancel = CancellationToken::new();
    let secret = password(fixture.password.as_deref());
    let done = Arc::new(AtomicBool::new(false));
    let now = |wanted: bool| {
        let (done, path) = (Arc::clone(&done), victim.clone());
        move || {
            if wanted && !done.swap(true, Ordering::Relaxed) {
                change.apply(&path);
            }
        }
    };
    let opening = now(matches!(during, During::Open));
    let sink = OpenProgressSink::every_report(move |_| opening());
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::user_started();
    let budget = TraversalBudget::new(TraversalLimits::default(), &cancel);
    let mut request = OpenRequest::new(&policy, &limits, &budget);
    request.password = secret.as_ref();
    request.progress = sink;
    if fixture.entry_point == EntryPoint::Explicit {
        request.open_as = Some(&fixture.format);
    }
    let told = |error: &ArchiveError| match error {
        ArchiveError::SourceChanged => Ok(()),
        error => Err(format!("{}: {error}", kind(error))),
    };
    let opened = if fixture.entry_point == EntryPoint::Scan {
        scan_entries_with_progress(&path, &policy, &limits, &cancel, &request.progress)
    } else {
        builtin_registry().open_request(&path, &request)
    };
    let snapshot = match opened {
        Ok(snapshot) => snapshot,
        Err(error) => return told(&error),
    };
    if matches!(during, During::Open) {
        if done.load(Ordering::Relaxed) {
            return Err(format!("opened with {} entries", snapshot.entries.len()));
        }
        return Ok(());
    }
    match during {
        During::Open => unreachable!("answered above"),
        During::Test => {
            let step = now(true);
            let limits = StreamLimits::user_started();
            let report = test_archive(
                &snapshot,
                &BTreeSet::new(),
                IntegrityMode::Test,
                &limits,
                &cancel,
                &mut |_| step(),
            );
            match report {
                Ok(report) if done.load(Ordering::Relaxed) => Err(format!(
                    "test {:?} {:?}",
                    report.outcome, report.archive_damage
                )),
                Ok(_) => Ok(()),
                Err(error) => told(&error),
            }
        }
        During::Extract => {
            let step = now(true);
            let report = extract_archive_with(
                &snapshot,
                &ExtractionSelection::All,
                &scratch.path("out"),
                &ExtractionOptions::default(),
                &ExtractionLimits::default(),
                &cancel,
                &mut |_| step(),
            );
            match report {
                Ok(report) => match &report.error {
                    Some(error) => told(error),
                    None if !done.load(Ordering::Relaxed) => Ok(()),
                    None => Err(format!(
                        "extracted, {:?} {:?}",
                        report.archive_damage, report.skipped
                    )),
                },
                Err(error) => told(&error),
            }
        }
        During::Messages => {
            if !snapshot.exports_messages() {
                return Ok(());
            }
            now(true)();
            let folder = scratch.path("messages");
            fs::create_dir(&folder).unwrap();
            let limits = ExtractionLimits::default();
            let written = message_files(&snapshot, &ExtractionSelection::All, &cancel)
                .and_then(|files| files.write_into(&folder, &limits, &cancel, &mut |_| {}));
            match written.map(|report| report.error) {
                Err(error) | Ok(Some(error)) => told(&error),
                Ok(None) => Err("messages".into()),
            }
        }
        During::Preview | During::PrivateCopy => {
            now(true)();
            let file = |entry: &&ArchiveEntry| entry.kind == EntryKind::File && entry.size > 0;
            let Some(entry) = snapshot.entries.iter().rfind(file) else {
                return Ok(());
            };
            let private = matches!(during, During::PrivateCopy);
            if private && !snapshot.supports_spooled_preview(entry.id) {
                return Ok(());
            }
            let read = if !private {
                preview_entry_payload(&snapshot, entry.id, &limits, &cancel).map(drop)
            } else {
                let limits = StreamLimits::user_started();
                let progress = OpenProgressSink::default();
                prepare_entry_preview_range(&snapshot, entry.id, &limits, &cancel, &progress)
                    .map(drop)
            };
            match read {
                Ok(()) => Err("read".into()),
                Err(error) => told(&error),
            }
        }
        During::Convert => {
            let step = now(true);
            let consent = ConversionConsent {
                allow_comment_loss: true,
                allow_encryption_loss: true,
                follow_links: false,
            };
            let options = ConversionOptions {
                format: ConversionFormat::Tar,
                consent,
            };
            let converted = convert_archive(
                &snapshot,
                &scratch.path("converted.tar"),
                options,
                &ExtractionLimits::default(),
                &cancel,
                &mut |_| step(),
            );
            match converted {
                Err(error) if done.load(Ordering::Relaxed) => told(&error),
                // An archive with entries that the other format cannot have.
                Err(_) => Ok(()),
                Ok(_) if done.load(Ordering::Relaxed) => Err("converted".into()),
                Ok(_) => Ok(()),
            }
        }
        During::Save => {
            let step = now(true);
            let last = snapshot.entries.iter().map(|entry| entry.id).max();
            let removed = last.into_iter().collect();
            let saved = save_archive_with_progress(
                &snapshot,
                ArchiveEdits {
                    removed: &removed,
                    renamed: &Renames::default(),
                    utf8: &Utf8Conversions::new(),
                    archive_comment: None,
                    new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
                    files: &NO_STAGED_FILES,
                },
                SaveTarget::NewFile(&scratch.path("saved.out")),
                &StreamLimits::user_started(),
                &cancel,
                &WorkProgressSink::new(move |_| step()),
            );
            match saved {
                Err(error) if done.load(Ordering::Relaxed) => told(&error),
                // Not a format or an archive that can be changed.
                Err(_) => Ok(()),
                Ok(_) if done.load(Ordering::Relaxed) => Err("saved".into()),
                Ok(_) => Ok(()),
            }
        }
    }
}
