//! Post-actions end to end, with a Trash that is a folder of the test. In
//! every failure the test compares the content of every source with what it
//! was before.

mod compression;
mod extraction;
mod moving;
// The sandboxed editions run none.
#[cfg(all(unix, not(arcforge_variant = "app-store")))]
mod programs;
#[cfg(windows)]
mod programs_windows;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use sha2::{Digest, Sha256};

use super::*;
use crate::archive::sevenz::SevenZipWriteOptions;
use crate::archive::stream::StreamFormat;
use crate::archive::tar::TarWriteOptions;
use crate::archive::{
    ArchiveError, ArchiveLimits, ArchivePassword, ArchiveSnapshot, CancellationToken, CreateFormat,
    CreateOptions, CreatedArchive, ExtractionLimits, FilenamePolicy, InputLimits, MIN_VOLUME_SIZE,
    NewArchiveEncryption, NewArchiveInputs, NotOpened, StreamLimits, VolumeKind, VolumeOptions,
    create_archive_encrypted, create_archive_files, open_archive, plan_new_archive_inputs,
};

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// A folder of one test, with `in`, `out` and `trash` in it.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        let path = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "arcforge-post-action-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        for name in ["in", "out", "trash"] {
            fs::create_dir_all(path.join(name)).unwrap();
        }
        Self(path)
    }

    fn at(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.at(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        path
    }

    /// A folder with files, an empty folder and names that are hard to
    /// handle, and a file beside it.
    fn inputs(&self) -> Vec<PathBuf> {
        self.write("in/Project/notes.txt", b"the notes");
        self.write("in/Project/Sources/-rf.txt", b"not an option");
        self.write("in/Project/Sources/empty", b"");
        self.write("in/Project/big.bin", &bytes(300_000));
        fs::create_dir(self.at("in/Project/Empty Folder")).unwrap();
        #[cfg(unix)]
        self.write("in/Project/it's a `test`.txt", b"shell");
        vec![
            self.at("in/Project"),
            self.write("in/letter.txt", b"a letter"),
        ]
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        #[cfg(unix)]
        make_writable(&self.0);
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(unix)]
fn make_writable(folder: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(folder, fs::Permissions::from_mode(0o700));
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            make_writable(&entry.path());
        }
    }
}

fn bytes(count: u32) -> Vec<u8> {
    // Xorshift, so that no format packs it smaller.
    let mut state = 2_463_534_242_u32;
    (0..count)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state >> 24) as u8
        })
        .collect()
}

/// Every item below `root` with the SHA-256 of each file: what a test
/// compares to show that a source is there and unchanged.
fn census(root: &Path) -> BTreeMap<PathBuf, String> {
    let mut found = BTreeMap::new();
    let mut waiting = vec![root.to_owned()];
    while let Some(folder) = waiting.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            let metadata = fs::symlink_metadata(&path).unwrap();
            let what = if metadata.is_dir() {
                waiting.push(path.clone());
                "folder".to_owned()
            } else if metadata.is_file() {
                Sha256::digest(fs::read(&path).unwrap())
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect()
            } else {
                "other".to_owned()
            };
            found.insert(path.strip_prefix(root).unwrap().to_owned(), what);
        }
    }
    found
}

type BeforeTrash = Box<dyn Fn(&Path)>;

/// The platform of a test. Its Trash is a folder, so no test ever moves a
/// file of this computer to the real one.
struct FakeHost {
    trash: PathBuf,
    /// Refuse an item after this many.
    refuse_after: Cell<Option<usize>>,
    /// Report success without moving anything.
    lie: Cell<bool>,
    /// Say where an item went, as macOS does and Windows does not.
    says_where: Cell<bool>,
    before_trash: RefCell<Option<BeforeTrash>>,
    trashed: Cell<usize>,
    revealed: RefCell<Vec<PathBuf>>,
    notices: RefCell<Vec<Notice>>,
    fail_reveal: Cell<bool>,
    /// The user stops while the system waits for the permission.
    unanswered: Cell<bool>,
    missing: Cell<Option<HostFeature>>,
}

impl FakeHost {
    fn new(folder: &Folder) -> Self {
        Self {
            trash: folder.at("trash"),
            refuse_after: Cell::new(None),
            lie: Cell::new(false),
            says_where: Cell::new(true),
            before_trash: RefCell::new(None),
            trashed: Cell::new(0),
            revealed: RefCell::default(),
            notices: RefCell::default(),
            fail_reveal: Cell::new(false),
            unanswered: Cell::new(false),
            missing: Cell::new(None),
        }
    }
}

impl PostActionHost for FakeHost {
    fn unavailable(&self, feature: HostFeature) -> Option<String> {
        (self.missing.get() == Some(feature)).then(|| "this system has none".to_owned())
    }

    fn reveal(&self, paths: &[PathBuf]) -> Result<(), String> {
        if self.fail_reveal.get() {
            return Err("the file manager did not answer".into());
        }
        self.revealed.borrow_mut().extend_from_slice(paths);
        Ok(())
    }

    fn notify(&self, notice: &Notice, cancel: &CancellationToken) -> Result<(), String> {
        if self.unanswered.get() {
            cancel.cancel();
            return Err("nobody answered".into());
        }
        self.notices.borrow_mut().push(notice.clone());
        Ok(())
    }

    fn trash(&self, path: &Path) -> Result<Trashed, String> {
        if let Some(before) = &*self.before_trash.borrow() {
            before(path);
        }
        if self
            .refuse_after
            .get()
            .is_some_and(|after| self.trashed.get() >= after)
        {
            return Err("the Trash cannot be opened".into());
        }
        self.trashed.set(self.trashed.get() + 1);
        if self.lie.get() {
            return Ok(Trashed::default());
        }
        let location = self.trash.join(path.file_name().unwrap());
        fs::rename(path, &location).map_err(|error| error.to_string())?;
        Ok(Trashed {
            location: self.says_where.get().then_some(location),
        })
    }
}

fn trash_plan() -> PostActionPlan {
    PostActionPlan {
        sources: SourceAction::Trash,
        ..PostActionPlan::default()
    }
}

fn move_plan(folder: &Path) -> PostActionPlan {
    PostActionPlan {
        sources: SourceAction::Move {
            folder: folder.to_owned(),
        },
        ..PostActionPlan::default()
    }
}

/// A name and the format of an archive for each format ArcForge writes.
fn every_format() -> Vec<(String, CreateFormat)> {
    let tar = |compression| {
        CreateFormat::Tar(TarWriteOptions {
            compression,
            ..TarWriteOptions::default()
        })
    };
    let mut formats = vec![
        ("new.zip".to_owned(), CreateFormat::Zip),
        ("new.7z".into(), CreateFormat::SevenZip(Default::default())),
        ("new.rar".into(), CreateFormat::Rar(Default::default())),
        ("new.tar".into(), tar(None)),
        (
            "new.tar.gz".into(),
            tar(TarWriteOptions::default().compression),
        ),
    ];
    for format in StreamFormat::ALL {
        if let Some(create) = CreateFormat::stream(format) {
            formats.push((format!("new.{}", format.extension()), create));
        }
    }
    formats
}

/// The inputs of a test with `format`, which can hold one file only.
fn inputs_of(folder: &Folder, format: &CreateFormat) -> Vec<PathBuf> {
    if matches!(format, CreateFormat::Stream(_)) {
        vec![folder.write("in/letter.txt", &bytes(50_000))]
    } else {
        folder.inputs()
    }
}

fn plan_inputs(sources: &[PathBuf]) -> NewArchiveInputs {
    plan_new_archive_inputs(
        sources,
        &InputLimits::from(&StreamLimits::user_started()),
        &CancellationToken::new(),
    )
    .unwrap()
}

fn write_archive(
    inputs: &NewArchiveInputs,
    destination: &Path,
    options: &CreateOptions,
    password: Option<&str>,
) -> CreatedArchive {
    let encryption = password.map(|password| NewArchiveEncryption {
        password: ArchivePassword::new(password.to_owned()).unwrap(),
        encrypt_names: true,
    });
    create_archive_encrypted(
        inputs,
        destination,
        options,
        encryption.as_ref(),
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap()
}

/// Create a ZIP of `sources` under `plan`, up to the actions.
fn create(
    folder: &Folder,
    host: &FakeHost,
    plan: &PostActionPlan,
    sources: &[PathBuf],
) -> PostActions {
    create_with(
        folder,
        host,
        plan,
        sources,
        "new.zip",
        &CreateOptions::default(),
        None,
    )
}

fn create_with(
    folder: &Folder,
    host: &FakeHost,
    plan: &PostActionPlan,
    sources: &[PathBuf],
    name: &str,
    options: &CreateOptions,
    password: Option<&str>,
) -> PostActions {
    let archive = folder.at("out").join(name);
    let prepared = PreparedPostActions::for_inputs(
        plan,
        PostActionOperation::Create,
        sources,
        std::slice::from_ref(&archive),
        &archive,
        host,
    )
    .unwrap();
    let inputs = plan_inputs(sources);
    let created = write_archive(&inputs, &archive, options, password);
    prepared.after_writing(vec![WrittenArchive::new(
        created.snapshot,
        ArchivedInputs::new(inputs.preview()).unwrap(),
    )])
}

fn open(path: &Path) -> ArchiveSnapshot {
    open_archive(
        path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap()
}

fn extraction_limits() -> ExtractionLimits {
    ExtractionLimits {
        stream: StreamLimits::user_started(),
        ..ExtractionLimits::default()
    }
}

fn run(actions: &mut PostActions, host: &FakeHost) -> PostActionReport {
    actions
        .run(host, &CancellationToken::new(), &mut |_| {})
        .clone()
}

fn retry(actions: &mut PostActions, step: PostActionStep, host: &FakeHost) -> PostActionReport {
    actions
        .retry(step, host, &CancellationToken::new(), &mut |_| {})
        .clone()
}

/// Why the source at `path` was kept.
#[track_caller]
fn kept(report: &PostActionReport, path: &Path) -> (KeptReason, String) {
    let source = report
        .steps
        .iter()
        .flat_map(|step| &step.sources)
        .find(|source| source.path == path)
        .unwrap_or_else(|| panic!("no source {}", path.display()));
    match &source.outcome {
        SourceOutcome::Kept { reason, detail, .. } => (*reason, detail.clone()),
        other => panic!("{} is not kept: {other:?}", path.display()),
    }
}

/// Put other bytes of the same length into a file and give it back its
/// modification time, so that only its content tells.
fn change_silently(path: &Path) {
    let modified = fs::metadata(path).unwrap().modified().unwrap();
    let mut bytes = fs::read(path).unwrap();
    for byte in &mut bytes {
        *byte ^= 0x5a;
    }
    let file = fs::File::options().write(true).open(path).unwrap();
    use std::io::Write;
    (&file).write_all(&bytes).unwrap();
    file.set_modified(modified).unwrap();
}

/// Put a new file with the same bytes and time at `path`.
fn replace(path: &Path) {
    let modified = fs::metadata(path).unwrap().modified().unwrap();
    let bytes = fs::read(path).unwrap();
    let other = path.with_file_name("other-file");
    fs::write(&other, &bytes).unwrap();
    fs::File::options()
        .write(true)
        .open(&other)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    fs::rename(&other, path).unwrap();
}

/// The archive is there, so what needs only its files happens, and the
/// sources stay where they are, as nothing was compared with them. After a
/// cancel nothing happens. The report never says that there is no archive.
#[test]
fn an_archive_that_did_not_open_again_keeps_its_sources() {
    let folder = Folder::new();
    let sources = folder.inputs();
    let archive = folder.at("out").join("new.7z");
    let options = CreateOptions {
        format: CreateFormat::SevenZip(SevenZipWriteOptions::level(0)),
        volumes: Some(VolumeOptions {
            size: MIN_VOLUME_SIZE,
            kind: VolumeKind::Numbered,
        }),
        ..CreateOptions::default()
    };
    let inputs = plan_inputs(&sources);
    let created = create_archive_files(
        &inputs,
        &archive,
        &options,
        None,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    let plan = PostActionPlan {
        reveal: true,
        ..trash_plan()
    };
    let after = |reason: NotOpened, host: &FakeHost| {
        let prepared = PreparedPostActions::for_inputs(
            &plan,
            PostActionOperation::Create,
            &sources,
            std::slice::from_ref(&archive),
            &archive,
            host,
        )
        .unwrap();
        let written = WrittenArchive::created(
            &created.report,
            Err(reason),
            &archive,
            None,
            ArchivedInputs::new(inputs.preview()).unwrap(),
        );
        prepared.after_writing(vec![written])
    };
    let host = FakeHost::new(&folder);
    let mut actions = after(NotOpened::Failed(ArchiveError::SourceChanged), &host);
    let report = run(&mut actions, &host);
    let first = &created.report.volumes[0];
    assert!(first.to_string_lossy().ends_with("new.7z.001"));
    assert_eq!(actions.archives(), std::slice::from_ref(first));
    for step in &report.steps {
        match step.step {
            PostActionStep::Reveal => assert_eq!(step.outcome, StepOutcome::Succeeded),
            _ => {
                let (reason, detail) = kept(&report, &sources[0]);
                assert_eq!(reason, KeptReason::NotVerified);
                assert!(
                    detail.contains("the new archive was not read back"),
                    "{detail}"
                );
            }
        }
    }
    assert!(sources.iter().all(|path| path.exists()));

    let mut actions = after(NotOpened::Canceled, &host);
    assert!(actions.is_refused());
    let report = run(&mut actions, &host);
    for step in &report.steps {
        let StepOutcome::NotRun { reason } = &step.outcome else {
            panic!("{step:?}");
        };
        assert_eq!(reason, "you stopped the work before it");
    }
    assert!(sources.iter().all(|path| path.exists()));
}
