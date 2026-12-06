//! A solid 7z or RAR whose `._` members come after a large file is decoded
//! once under Apply and Leave Out (#578), with the same output, report and
//! review as when its members were read in a pass of their own.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::super::{
    AppleDoubleChoice, ArchiveError, ArchiveSnapshot, CancellationToken, ConflictChoice, EntryId,
    ExtractionLimits, ExtractionOptions, ExtractionPreview, ExtractionReport, ExtractionSelection,
    ExtractionStatus, Placement, ReviewAnswer, ReviewPoint, Reviewed, decode_passes,
    extract_archive_reviewed, extract_archive_with,
};
use crate::archive::apple_double::build;
use crate::archive::free_space::test_space;
use crate::archive::rar::RarWriteOptions;
use crate::archive::{
    ArchiveLimits, CreateFormat, CreateOptions, DecoderMemory, FilenamePolicy, InputLimits,
    MemoryLimit, StreamLimits, WorkProgressSink, check_apple_double, create_archive_encrypted,
    open_archive, plan_new_archive_inputs,
};

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Stored before the members, so a member is reached only through it.
const BIG: usize = 3 * 1024 * 1024;

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "arcforge-spool-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn write(&self, name: &str, bytes: &[u8]) {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn big() -> Vec<u8> {
    (0..BIG).map(|at| b"solid stream text\n"[at % 18]).collect()
}

fn member() -> Vec<u8> {
    let mut finder = [0; 32];
    finder[..8].copy_from_slice(b"TEXTttxt");
    build(finder, &[("com.example.a", b"first")], b"fork")
}

/// The files, in archive order: a large file and another before the
/// members, a `._` file that is not AppleDouble, and a file after them.
fn files() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("Notes/a.txt", big()),
        ("Notes/plain", b"plain".to_vec()),
        ("__MACOSX/Notes/._a.txt", member()),
        ("__MACOSX/Notes/._plain", b"just a file".to_vec()),
        ("zz-after.txt", b"after the members".to_vec()),
    ]
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    SevenZip,
    Rar,
}

const KINDS: [Kind; 2] = [Kind::SevenZip, Kind::Rar];

/// A solid archive of [`files`] in `folder`.
fn archive(folder: &Folder, kind: Kind) -> PathBuf {
    match kind {
        Kind::SevenZip => {
            // ArcForge writes each 7z file on its own; this writer makes
            // one solid LZMA2 block of them, in this order.
            let files = files();
            let mut writer =
                sevenz_rust2::ArchiveWriter::new(std::io::Cursor::new(Vec::new())).unwrap();
            writer
                .push_archive_entries(
                    files
                        .iter()
                        .map(|(name, _)| sevenz_rust2::ArchiveEntry::new_file(name))
                        .collect(),
                    files
                        .iter()
                        .map(|(_, bytes)| sevenz_rust2::SourceReader::new(bytes.as_slice()))
                        .collect(),
                )
                .unwrap();
            let path = folder.path("solid.7z");
            fs::write(&path, writer.finish().unwrap().into_inner()).unwrap();
            path
        }
        Kind::Rar => {
            for (name, bytes) in files() {
                folder.write(&format!("items/{name}"), &bytes);
            }
            let sources =
                ["Notes", "__MACOSX", "zz-after.txt"].map(|name| folder.path("items").join(name));
            let cancel = CancellationToken::new();
            let inputs =
                plan_new_archive_inputs(&sources, &InputLimits::default(), &cancel).unwrap();
            let path = folder.path("solid.rar");
            create_archive_encrypted(
                &inputs,
                &path,
                &CreateOptions {
                    format: CreateFormat::Rar(RarWriteOptions {
                        solid: true,
                        ..RarWriteOptions::default()
                    }),
                    ..CreateOptions::default()
                },
                None,
                &StreamLimits::default(),
                &cancel,
                &mut |_| {},
            )
            .unwrap();
            path
        }
    }
}

/// The archive at `path`, opened afresh: nothing is known of its members.
fn open(path: &Path) -> ArchiveSnapshot {
    let snapshot = open_archive(
        path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let position = |name: &str| id(&snapshot, name);
    assert!(position("Notes/a.txt") < position("__MACOSX/Notes/._a.txt"));
    assert!(position("__MACOSX/Notes/._plain") < position("zz-after.txt"));
    snapshot
}

fn id(snapshot: &ArchiveSnapshot, name: &str) -> EntryId {
    snapshot
        .entries
        .iter()
        .find(|entry| entry.name.display.trim_end_matches('/') == name)
        .unwrap_or_else(|| panic!("{name} is listed"))
        .id
}

/// The choices that read the members first: Leave Out everywhere, and
/// Apply where it is available.
fn choices() -> Vec<AppleDoubleChoice> {
    let mut choices = vec![AppleDoubleChoice::Skip];
    if cfg!(target_os = "macos") {
        choices.push(AppleDoubleChoice::Apply);
    }
    choices
}

fn options(apple_double: AppleDoubleChoice, placement: Placement) -> ExtractionOptions {
    ExtractionOptions {
        apple_double,
        placement,
        ..ExtractionOptions::default()
    }
}

/// Every file below `root`, folders with a trailing slash, sorted.
fn tree(root: &Path) -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    let mut stack = vec![(PathBuf::new(), String::new())];
    while let Some((relative, prefix)) = stack.pop() {
        let Ok(items) = fs::read_dir(root.join(&relative)) else {
            continue;
        };
        for item in items {
            let item = item.unwrap();
            let path = relative.join(item.file_name());
            let name = format!("{prefix}{}", item.file_name().to_string_lossy());
            if item.file_type().unwrap().is_dir() {
                found.push((format!("{name}/"), Vec::new()));
                stack.push((path, format!("{name}/")));
            } else {
                found.push((name, fs::read(root.join(&path)).unwrap()));
            }
        }
    }
    found.sort();
    found
}

/// What a report says, without where it went.
fn summary(report: &ExtractionReport) -> String {
    let mut report = report.clone();
    report.destination.clear();
    format!("{report:?}")
}

/// The decodes of a solid stream that `work` starts.
fn decodes<T>(work: impl FnOnce() -> T) -> (T, u64) {
    let before = decode_passes::count();
    let result = work();
    (result, decode_passes::count() - before)
}

fn extract(
    snapshot: &ArchiveSnapshot,
    output: &Path,
    options: &ExtractionOptions,
) -> Result<ExtractionReport, ArchiveError> {
    extract_archive_with(
        snapshot,
        &ExtractionSelection::All,
        output,
        options,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
}

fn reviewed(
    snapshot: &ArchiveSnapshot,
    output: &Path,
    options: &ExtractionOptions,
    point: ReviewPoint,
    review: &mut dyn FnMut(ExtractionPreview) -> Result<ReviewAnswer, ArchiveError>,
) -> Result<Reviewed, ArchiveError> {
    extract_archive_reviewed(
        snapshot,
        &ExtractionSelection::All,
        output,
        options,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
        point,
        review,
    )
}

/// Read every member of `snapshot`, as a review before the extraction did.
fn read_members(snapshot: &ArchiveSnapshot) {
    let ids: Vec<EntryId> = snapshot.entries.iter().map(|entry| entry.id).collect();
    check_apple_double(
        snapshot,
        ids,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &WorkProgressSink::default(),
    )
    .unwrap();
}

#[test]
fn a_solid_archive_is_decoded_once_with_the_same_output() {
    for kind in KINDS {
        let folder = Folder::new();
        let path = archive(&folder, kind);
        for choice in choices() {
            let options = options(choice, Placement::NewDirectory);
            let spooled = folder.path(&format!("{choice:?}-spooled"));
            let (report, passes) = decodes(|| extract(&open(&path), &spooled, &options));
            let report = report.unwrap();
            assert_eq!(passes, 1, "{kind:?} {choice:?}");
            assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
            // As before: the members are read in a pass of their own, and
            // the extraction decodes the archive again.
            let separate = folder.path(&format!("{choice:?}-separate"));
            let snapshot = open(&path);
            let (expected, passes) = decodes(|| {
                read_members(&snapshot);
                extract(&snapshot, &separate, &options).unwrap()
            });
            assert_eq!(passes, 2, "{kind:?} {choice:?}");
            assert_eq!(tree(&spooled), tree(&separate), "{kind:?} {choice:?}");
            assert_eq!(summary(&report), summary(&expected), "{kind:?} {choice:?}");
            assert_eq!(report.bytes_written, BIG as u64 + 5 + 11 + 17);
            assert_eq!(
                fs::read(spooled.join("Notes/a.txt")).unwrap(),
                big(),
                "{kind:?} {choice:?}"
            );
            assert!(!spooled.join("__MACOSX/Notes/._a.txt").exists());
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                for name in ["Notes/a.txt", "Notes/plain", "zz-after.txt"] {
                    let mode = |root: &Path| fs::metadata(root.join(name)).unwrap().mode();
                    assert_eq!(
                        mode(&spooled),
                        mode(&separate),
                        "{kind:?} {choice:?} {name}"
                    );
                }
            }
            #[cfg(target_os = "macos")]
            if choice == AppleDoubleChoice::Apply {
                let attribute = |root: &Path| {
                    let mut value = vec![0; 64];
                    let length = rustix::fs::getxattr(
                        root.join("Notes/a.txt"),
                        "com.example.a",
                        &mut value[..],
                    )
                    .unwrap();
                    value.truncate(length);
                    value
                };
                assert_eq!(attribute(&spooled), b"first");
                assert_eq!(attribute(&separate), b"first");
            }
        }
    }
}

/// A folder made in `/tmp` takes its group, wheel, which a user who is not
/// root cannot give a stage. The staged files are then copied into place,
/// and the archive is still decoded once.
#[cfg(target_os = "macos")]
#[test]
fn a_destination_whose_group_a_stage_cannot_take_is_decoded_once() {
    for kind in KINDS {
        let folder = Folder::new();
        let path = archive(&folder, kind);
        let shared = Folder(PathBuf::from("/tmp").join(format!(
            "arcforge-spool-group-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        )));
        fs::create_dir(&shared.0).unwrap();
        let options = options(AppleDoubleChoice::Skip, Placement::NewDirectory);
        let output = shared.path("out");
        let (report, passes) = decodes(|| extract(&open(&path), &output, &options));
        let report = report.unwrap();
        assert_eq!(
            (passes, report.status),
            (1, ExtractionStatus::Completed),
            "{kind:?}"
        );
        let separate = folder.path("separate");
        let snapshot = open(&path);
        read_members(&snapshot);
        let expected = extract(&snapshot, &separate, &options).unwrap();
        assert_eq!(tree(&output), tree(&separate), "{kind:?}");
        assert_eq!(summary(&report), summary(&expected), "{kind:?}");
        // Each file has the group a file created in the folder has.
        use std::os::unix::fs::MetadataExt;
        let group = fs::metadata(&output).unwrap().gid();
        for name in ["Notes/a.txt", "Notes/plain", "zz-after.txt"] {
            assert_eq!(fs::metadata(output.join(name)).unwrap().gid(), group);
        }
    }
}

/// Stages go in `home` instead of the system's folders while the value
/// lives, so a test can see them.
#[cfg(unix)]
struct Homes;

#[cfg(unix)]
impl Homes {
    fn at(home: &Path) -> Self {
        use std::os::unix::fs::PermissionsExt;
        fs::create_dir(home).unwrap();
        fs::set_permissions(home, fs::Permissions::from_mode(0o700)).unwrap();
        super::super::stage::TEST_SOURCES.with(|slot| {
            slot.replace(Some(super::super::stage::Sources {
                var_tmp: Some(home.to_owned()),
                ..super::super::stage::Sources::default()
            }))
        });
        Self
    }
}

#[cfg(unix)]
impl Drop for Homes {
    fn drop(&mut self) {
        super::super::stage::TEST_SOURCES.with(|slot| slot.replace(None));
    }
}

/// Where the stages of an extraction go, for a test to see them: on macOS
/// and Linux a home folder in the test's folder, which the stage code uses
/// while the value lives; on Windows the folder the extraction writes in,
/// which holds its hidden stage.
struct Stages {
    folder: PathBuf,
    #[cfg(unix)]
    _homes: Homes,
}

impl Stages {
    /// For an extraction into `output`, in `folder`, with `placement`.
    fn new(folder: &Folder, output: &Path, placement: Placement) -> Self {
        #[cfg(unix)]
        {
            let _ = (output, placement);
            let home = folder.path("home");
            let homes = Homes::at(&home);
            Self {
                folder: home,
                _homes: homes,
            }
        }
        #[cfg(not(unix))]
        {
            let _ = folder;
            let folder = match placement {
                Placement::NewDirectory => output.parent().unwrap().to_owned(),
                Placement::ExistingDirectory => output.to_owned(),
            };
            Self { folder }
        }
    }

    /// The stages there now.
    fn listed(&self) -> Vec<String> {
        listed(&self.folder)
            .into_iter()
            .filter(|name| name.starts_with(".arcforge-spool-"))
            .collect()
    }

    /// The one stage there.
    fn stage(&self) -> PathBuf {
        let stages = self.listed();
        assert_eq!(stages.len(), 1, "{stages:?}");
        self.folder.join(&stages[0])
    }

    /// The files in the one stage there.
    fn staged(&self) -> Vec<String> {
        listed(&self.stage())
    }
}

/// What a stage holds while a review waits, here the large file, the
/// other before the members and both members, and on macOS and Linux the
/// stage's lock.
fn waiting() -> Vec<&'static str> {
    let mut names = vec!["0.part", "1.part", "2.part", "3.part"];
    if cfg!(unix) {
        names.push("lock");
    }
    names
}

/// The names in `folder`.
fn listed(folder: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// The volume and number of the file at `path`, read through its handle.
fn identity(path: &Path) -> (u64, u64) {
    use cap_fs_ext::MetadataExt as _;
    let metadata = cap_std::fs::File::open_ambient(path, cap_std::ambient_authority())
        .unwrap()
        .metadata()
        .unwrap();
    (metadata.dev(), metadata.ino())
}

/// The access entries of the file at `path`, as `icacls` lists them,
/// without the path and the indent that follows its length.
#[cfg(windows)]
fn access(path: &Path) -> Vec<String> {
    let output = std::process::Command::new("icacls")
        .arg(path)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stdout)
        .replace(&*path.to_string_lossy(), "")
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

#[test]
fn cancel_at_review_writes_nothing_and_removes_the_stage() {
    for kind in KINDS {
        let folder = Folder::new();
        let path = archive(&folder, kind);
        let output = folder.path("out");
        let stages = Stages::new(&folder, &output, Placement::NewDirectory);
        let mut asked = 0;
        let (result, passes) = decodes(|| {
            reviewed(
                &open(&path),
                &output,
                &options(AppleDoubleChoice::Skip, Placement::NewDirectory),
                ReviewPoint::Always,
                &mut |preview| {
                    asked += 1;
                    assert_eq!(preview.blocked, 0);
                    assert!(!output.exists());
                    assert_eq!(stages.staged(), waiting(), "{kind:?}");
                    // Another run that stages beside it leaves it alone.
                    #[cfg(windows)]
                    {
                        let holder = cap_std::fs::Dir::open_ambient_dir(
                            &stages.folder,
                            cap_std::ambient_authority(),
                        )
                        .unwrap();
                        assert_eq!(super::sweep(&holder), 0);
                        assert_eq!(stages.staged(), waiting(), "{kind:?}");
                    }
                    Err(ArchiveError::Cancelled)
                },
            )
        });
        assert_eq!(result.unwrap_err(), ArchiveError::Cancelled);
        assert_eq!((asked, passes), (1, 1), "{kind:?}");
        assert!(!output.exists());
        assert_eq!(stages.listed(), Vec::<String>::new());
    }
}

#[test]
fn a_reviewed_extraction_goes_on_from_the_held_stream() {
    for kind in KINDS {
        let folder = Folder::new();
        let path = archive(&folder, kind);
        let separate = folder.path("separate");
        let snapshot = open(&path);
        let options = options(AppleDoubleChoice::Skip, Placement::NewDirectory);
        read_members(&snapshot);
        let expected = extract(&snapshot, &separate, &options).unwrap();
        let output = folder.path("out");
        let stages = Stages::new(&folder, &output, Placement::NewDirectory);
        let mut previews = Vec::new();
        let mut staged_big = None;
        let (result, passes) = decodes(|| {
            reviewed(
                &open(&path),
                &output,
                &options,
                ReviewPoint::Always,
                &mut |preview| {
                    previews.push(preview);
                    staged_big = Some(identity(&stages.stage().join("0.part")));
                    Ok(ReviewAnswer::Extract(options.clone()))
                },
            )
        });
        let Ok(Reviewed::Extracted(report)) = result else {
            panic!("{kind:?}: {result:?}");
        };
        assert_eq!(passes, 1, "{kind:?}");
        // The large file was moved into place, not copied, and has what a
        // file created in its folder has.
        #[cfg(any(target_os = "macos", target_os = "linux", windows))]
        assert_eq!(
            Some(identity(&output.join("Notes/a.txt"))),
            staged_big,
            "{kind:?}"
        );
        #[cfg(windows)]
        {
            fs::write(output.join("Notes/created"), b"created").unwrap();
            assert_eq!(
                access(&output.join("Notes/a.txt")),
                access(&output.join("Notes/created")),
                "{kind:?}"
            );
            fs::remove_file(output.join("Notes/created")).unwrap();
        }
        assert_eq!(stages.listed(), Vec::<String>::new());
        assert_eq!(tree(&output), tree(&separate), "{kind:?}");
        assert_eq!(summary(&report), summary(&expected), "{kind:?}");
        // The review is the one a preview gives.
        let preview = crate::archive::preview_extraction(
            &snapshot,
            &ExtractionSelection::All,
            &folder.path("other"),
            &options,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap();
        assert_eq!(previews.len(), 1);
        assert_eq!(previews[0].items.len(), preview.items.len());
        assert_eq!(previews[0].total_bytes, preview.total_bytes);
        assert_eq!(previews[0].warnings, preview.warnings);
        assert_eq!(
            format!("{:?}", previews[0].apple_double),
            format!("{:?}", preview.apple_double)
        );
    }
}

#[test]
fn a_source_changed_during_review_writes_nothing() {
    for kind in KINDS {
        let folder = Folder::new();
        let path = archive(&folder, kind);
        let output = folder.path("out");
        let stages = Stages::new(&folder, &output, Placement::NewDirectory);
        let options = options(AppleDoubleChoice::Skip, Placement::NewDirectory);
        let result = reviewed(
            &open(&path),
            &output,
            &options,
            ReviewPoint::Always,
            &mut |_| {
                let mut bytes = fs::read(&path).unwrap();
                bytes.extend_from_slice(b"changed");
                fs::write(&path, bytes).unwrap();
                Ok(ReviewAnswer::Extract(options.clone()))
            },
        );
        assert_eq!(result.unwrap_err(), ArchiveError::SourceChanged, "{kind:?}");
        assert!(!output.exists());
        assert_eq!(stages.listed(), Vec::<String>::new());
    }
}

/// The folder `output` holding an older `Notes/a.txt` and `zz-after.txt`.
fn existing(output: &Path) {
    fs::create_dir_all(output.join("Notes")).unwrap();
    fs::write(output.join("Notes/a.txt"), b"older").unwrap();
    fs::write(output.join("zz-after.txt"), b"older after").unwrap();
}

#[test]
fn conflicts_are_reviewed_and_resolved_on_the_held_stream() {
    for kind in KINDS {
        for choice in [
            ConflictChoice::Replace,
            ConflictChoice::KeepBoth,
            ConflictChoice::Skip,
        ] {
            let folder = Folder::new();
            let path = archive(&folder, kind);
            let output = folder.path("out");
            existing(&output);
            let stages = Stages::new(&folder, &output, Placement::ExistingDirectory);
            let stop = options(AppleDoubleChoice::Skip, Placement::ExistingDirectory);
            let mut blocked = Vec::new();
            let (result, passes) = decodes(|| {
                reviewed(
                    &open(&path),
                    &output,
                    &stop,
                    ReviewPoint::OnConflicts,
                    &mut |preview| {
                        blocked.push(preview.blocked);
                        Ok(ReviewAnswer::Extract(ExtractionOptions {
                            files: choice,
                            ..stop.clone()
                        }))
                    },
                )
            });
            let Ok(Reviewed::Extracted(report)) = result else {
                panic!("{kind:?} {choice:?}: {result:?}");
            };
            assert_eq!((blocked, passes), (vec![2], 1), "{kind:?} {choice:?}");
            assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
            let read = |name: &str| fs::read(output.join(name)).unwrap();
            match choice {
                ConflictChoice::Replace => {
                    assert_eq!(read("Notes/a.txt"), big());
                    assert_eq!(read("zz-after.txt"), b"after the members");
                    assert_eq!(report.replaced.len(), 2);
                }
                ConflictChoice::KeepBoth => {
                    assert_eq!(read("Notes/a.txt"), b"older");
                    // Finder's form on macOS, the file managers' elsewhere.
                    let kept = |stem: &str| {
                        if cfg!(target_os = "macos") {
                            format!("{stem} 2.txt")
                        } else {
                            format!("{stem} (2).txt")
                        }
                    };
                    assert_eq!(read(&kept("Notes/a")), big());
                    assert_eq!(read(&kept("zz-after")), b"after the members");
                    assert_eq!(report.kept_both.len(), 2);
                }
                _ => {
                    assert_eq!(read("Notes/a.txt"), b"older");
                    assert_eq!(read("zz-after.txt"), b"older after");
                    assert_eq!(report.skipped.len(), 2);
                }
            }
            assert_eq!(read("Notes/plain"), b"plain");
            assert_eq!(stages.listed(), Vec::<String>::new());
        }
    }
}

#[test]
fn without_room_for_the_stage_the_extraction_is_as_before() {
    for kind in KINDS {
        let folder = Folder::new();
        let path = archive(&folder, kind);
        let output = folder.path("out");
        let stages = Stages::new(&folder, &output, Placement::NewDirectory);
        let _space = test_space::set(crate::archive::FREE_SPACE_RESERVE + 1024);
        let (result, passes) = decodes(|| {
            extract(
                &open(&path),
                &output,
                &options(AppleDoubleChoice::Skip, Placement::NewDirectory),
            )
        });
        assert!(
            matches!(result, Err(ArchiveError::InsufficientSpace { .. })),
            "{kind:?}: {result:?}"
        );
        // The members were read in a pass of their own; the extraction
        // stopped before it decoded anything.
        assert_eq!(passes, 1, "{kind:?}");
        assert!(!output.exists());
        assert_eq!(stages.listed(), Vec::<String>::new());
    }
}

#[test]
fn a_failure_after_the_review_removes_the_stage() {
    for kind in KINDS {
        let folder = Folder::new();
        let path = archive(&folder, kind);
        let output = folder.path("out");
        let stages = Stages::new(&folder, &output, Placement::NewDirectory);
        let snapshot = open(&path);
        let after = id(&snapshot, "zz-after.txt");
        let report = super::super::extract_impl(
            &snapshot,
            &ExtractionSelection::All,
            &output,
            &options(AppleDoubleChoice::Skip, Placement::NewDirectory),
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
            Some(&|stage| match stage {
                super::super::TestStage::BeforeEntry(entry) if entry == after => {
                    Err(std::io::Error::other("fixture failure"))
                }
                _ => Ok(()),
            }),
        )
        .unwrap();
        assert_eq!(report.status, ExtractionStatus::Failed, "{kind:?}");
        // What was written before the failure stays, as always.
        assert_eq!(fs::read(output.join("Notes/a.txt")).unwrap(), big());
        assert!(!output.join("zz-after.txt").exists());
        assert_eq!(stages.listed(), Vec::<String>::new());
    }
}

/// A file the read staged is not written until it is moved into place:
/// a run that stops before the move reports nothing written, so the
/// desktop can still ask for memory and say nothing was written, and one
/// that stops after it reports the moved file (#579).
#[test]
fn a_staged_file_counts_as_written_once_it_is_moved() {
    for kind in KINDS {
        for (stop_at, written) in [("Notes/a.txt", false), ("Notes/plain", true)] {
            let folder = Folder::new();
            let path = archive(&folder, kind);
            let output = folder.path("out");
            fs::create_dir_all(output.join("Notes")).unwrap();
            let stages = Stages::new(&folder, &output, Placement::ExistingDirectory);
            let snapshot = open(&path);
            let stop = id(&snapshot, stop_at);
            let report = super::super::extract_impl(
                &snapshot,
                &ExtractionSelection::All,
                &output,
                &options(AppleDoubleChoice::Skip, Placement::ExistingDirectory),
                &ExtractionLimits::default(),
                &CancellationToken::new(),
                &mut |_| {},
                Some(&|stage| match stage {
                    super::super::TestStage::BeforeEntry(entry) if entry == stop => {
                        Err(std::io::Error::other("fixture failure"))
                    }
                    _ => Ok(()),
                }),
            )
            .unwrap();
            let case = format!("{kind:?} stopped at {stop_at}");
            assert_eq!(report.status, ExtractionStatus::Failed, "{case}");
            assert!(!report.destination_created, "{case}");
            assert_eq!(report.directories_created, 0, "{case}");
            assert_eq!(report.links_created, 0, "{case}");
            assert!(report.incomplete.is_none(), "{case}");
            if written {
                assert_eq!(report.files_written, 1, "{case}");
                assert_eq!(report.bytes_written, BIG as u64, "{case}");
                assert_eq!(fs::read(output.join("Notes/a.txt")).unwrap(), big());
            } else {
                assert_eq!(report.files_written, 0, "{case}");
                assert_eq!(report.bytes_written, 0, "{case}");
                assert!(!output.join("Notes/a.txt").exists(), "{case}");
            }
            assert_eq!(stages.listed(), Vec::<String>::new(), "{case}");
        }
    }
}

#[test]
fn changed_options_let_the_held_read_go() {
    for kind in KINDS {
        let folder = Folder::new();
        let path = archive(&folder, kind);
        let output = folder.path("out");
        let skip = options(AppleDoubleChoice::Skip, Placement::NewDirectory);
        let keep = options(AppleDoubleChoice::Keep, Placement::NewDirectory);
        let (result, passes) = decodes(|| {
            reviewed(
                &open(&path),
                &output,
                &skip,
                ReviewPoint::Always,
                &mut |_| Ok(ReviewAnswer::Extract(keep.clone())),
            )
        });
        let Ok(Reviewed::Extracted(report)) = result else {
            panic!("{kind:?}: {result:?}");
        };
        // The members kept as files were never staged for Keep: the
        // extraction starts over.
        assert_eq!(passes, 2, "{kind:?}");
        assert_eq!(report.status, ExtractionStatus::Completed);
        assert_eq!(
            fs::read(output.join("__MACOSX/Notes/._a.txt")).unwrap(),
            member()
        );
    }
}

/// A decoder that needs more memory than the extraction may give it stops
/// the read before anything is written, as a pass of its own would, and
/// leaves no stage: the desktop then asks for the memory and starts the
/// extraction again.
#[test]
fn a_decoder_over_the_memory_bound_stops_the_read_and_writes_nothing() {
    let folder = Folder::new();
    let path = archive(&folder, Kind::SevenZip);
    let output = folder.path("out");
    let stages = Stages::new(&folder, &output, Placement::NewDirectory);
    let mut limits = ExtractionLimits::default();
    limits.stream.decoder_memory = DecoderMemory::Allowed(1024 * 1024);
    let (result, passes) = decodes(|| {
        extract_archive_with(
            &open(&path),
            &ExtractionSelection::All,
            &output,
            &options(AppleDoubleChoice::Skip, Placement::NewDirectory),
            &limits,
            &CancellationToken::new(),
            &mut |_| {},
        )
    });
    assert!(
        matches!(
            result,
            Err(ArchiveError::MemoryNeeded {
                limit: MemoryLimit::Allowed { bytes: 1_048_576 },
                ..
            })
        ),
        "{result:?}"
    );
    assert_eq!(passes, 0);
    assert!(!output.exists());
    assert_eq!(stages.listed(), Vec::<String>::new());
}

/// A folder that passes its files access entries the stage does not get
/// receives a copy, which gets them as a file created there does.
#[cfg(windows)]
#[test]
fn a_folder_that_passes_other_access_receives_a_copy() {
    for kind in KINDS {
        let folder = Folder::new();
        let path = archive(&folder, kind);
        let output = folder.path("out");
        fs::create_dir_all(output.join("Notes")).unwrap();
        // Read and run for the local Users group, on the files in Notes.
        let granted = std::process::Command::new("icacls")
            .arg(output.join("Notes"))
            .args(["/grant", "*S-1-5-32-545:(OI)(RX)"])
            .output()
            .unwrap();
        assert!(granted.status.success(), "{granted:?}");
        let stages = Stages::new(&folder, &output, Placement::ExistingDirectory);
        let options = options(AppleDoubleChoice::Skip, Placement::ExistingDirectory);
        let mut staged_big = None;
        let (result, passes) = decodes(|| {
            reviewed(
                &open(&path),
                &output,
                &options,
                ReviewPoint::Always,
                &mut |_| {
                    staged_big = Some(identity(&stages.stage().join("0.part")));
                    Ok(ReviewAnswer::Extract(options.clone()))
                },
            )
        });
        let Ok(Reviewed::Extracted(report)) = result else {
            panic!("{kind:?}: {result:?}");
        };
        assert_eq!(
            (passes, report.status),
            (1, ExtractionStatus::Completed),
            "{kind:?}"
        );
        let placed = output.join("Notes/a.txt");
        assert_eq!(fs::read(&placed).unwrap(), big());
        assert_ne!(Some(identity(&placed)), staged_big, "{kind:?}");
        fs::write(output.join("Notes/created"), b"created").unwrap();
        assert_eq!(
            access(&placed),
            access(&output.join("Notes/created")),
            "{kind:?}"
        );
        assert_eq!(stages.listed(), Vec::<String>::new());
    }
}

/// A stage that a run left when it ended is removed by the next run that
/// stages in the same folder, with the files it held.
#[cfg(unix)]
#[test]
fn a_spool_left_by_an_ended_run_is_swept() {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let folder = Folder::new();
    fs::set_permissions(&folder.0, fs::Permissions::from_mode(0o700)).unwrap();
    let stage = folder.path(".arcforge-spool-0123456789abcdef0123456789abcdef");
    fs::DirBuilder::new().mode(0o700).create(&stage).unwrap();
    let dir = cap_std::fs::Dir::open_ambient_dir(&stage, cap_std::ambient_authority()).unwrap();
    drop(super::super::stage::lock_stage(&dir).unwrap());
    for number in 0..6 {
        fs::write(stage.join(format!("{number}.part")), b"decoded").unwrap();
    }
    let holder =
        cap_std::fs::Dir::open_ambient_dir(&folder.0, cap_std::ambient_authority()).unwrap();
    // Anything else in it is not a stage's, and it stays.
    fs::write(stage.join("notes.txt"), b"mine").unwrap();
    assert_eq!(super::super::stage::sweep(&holder), 0);
    fs::remove_file(stage.join("notes.txt")).unwrap();
    assert_eq!(super::super::stage::sweep(&holder), 1);
    assert_eq!(listed(&folder.0), Vec::<String>::new());
}

/// A stage that a run left when it ended is removed by the next run that
/// stages in the same folder, with its files. One that a run holds open, or
/// whose file it holds open, and one that holds anything else, stay.
#[cfg(windows)]
#[test]
fn a_spool_left_by_an_ended_run_is_swept() {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ: u32 = 1;
    let folder = Folder::new();
    let stage = |digit: char| {
        let path = folder.path(&format!(".arcforge-spool-{}", digit.to_string().repeat(32)));
        fs::create_dir(&path).unwrap();
        for number in 0..3 {
            fs::write(path.join(format!("{number}.part")), b"decoded").unwrap();
        }
        path
    };
    let (left, held, open, other) = (stage('0'), stage('1'), stage('2'), stage('3'));
    // As a run holds its stage: open, and not to be renamed or removed.
    let holding_stage =
        cap_std::fs::Dir::open_ambient_dir(&held, cap_std::ambient_authority()).unwrap();
    // As it holds a file it staged: written, and read by others only.
    let holding_file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .share_mode(FILE_SHARE_READ)
        .open(open.join("3.part"))
        .unwrap();
    fs::write(other.join("notes.txt"), b"mine").unwrap();
    let holder =
        cap_std::fs::Dir::open_ambient_dir(&folder.0, cap_std::ambient_authority()).unwrap();
    assert_eq!(super::sweep(&holder), 1);
    assert!(!left.exists());
    assert_eq!(listed(&held).len(), 3);
    assert_eq!(listed(&open).len(), 4);
    assert_eq!(listed(&other).len(), 4);
    drop((holding_stage, holding_file));
    assert_eq!(super::sweep(&holder), 2);
    assert!(!held.exists());
    assert!(!open.exists());
    assert!(other.exists());
}
