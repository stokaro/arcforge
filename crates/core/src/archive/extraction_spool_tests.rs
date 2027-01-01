//! A solid 7z or RAR whose `._` members come after a large file is decoded
//! once under Apply and Leave Out (#578), with the same output, report and
//! review as when its members were read in a pass of their own.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::super::{
    AppleDoubleChoice, ArchiveError, ArchiveSnapshot, CancellationToken, ConflictChoice, EntryId,
    ExtractionLimits, ExtractionOptions, ExtractionPhase, ExtractionPreview, ExtractionReport,
    ExtractionSelection, ExtractionStatus, Placement, ReviewAnswer, ReviewPoint, Reviewed,
    decode_passes, extract_archive_reviewed, extract_archive_with,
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

#[cfg(target_os = "macos")]
#[test]
fn macos_checking_a_solid_archive_does_not_count_the_same_selection_twice() {
    let folder = Folder::new();
    // Keep the five-file fixture's member order, but run beyond the
    // first progress sample before reaching the metadata.
    let names = (0..256)
        .map(|id| format!("Notes/page-{id}"))
        .collect::<Vec<_>>();
    let mut items = files();
    items.splice(1..1, names.iter().map(|name| (name.as_str(), vec![b'x'])));
    let mut writer = sevenz_rust2::ArchiveWriter::new(std::io::Cursor::new(Vec::new())).unwrap();
    writer
        .push_archive_entries(
            items
                .iter()
                .map(|(name, _)| sevenz_rust2::ArchiveEntry::new_file(name))
                .collect(),
            items
                .iter()
                .map(|(_, data)| sevenz_rust2::SourceReader::new(data.as_slice()))
                .collect(),
        )
        .unwrap();
    folder.write("many.7z", &writer.finish().unwrap().into_inner());
    let snapshot = open(&folder.path("many.7z"));
    let mut counts = Vec::new();
    let result = extract_archive_reviewed(
        &snapshot,
        &ExtractionSelection::All,
        &folder.path("result"),
        &options(AppleDoubleChoice::Skip, Placement::NewDirectory),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |sample| {
            if sample.phase == ExtractionPhase::Checking && sample.completed_entries > 0 {
                counts.push(sample.completed_entries);
            }
        },
        ReviewPoint::OnConflicts,
        &mut |_| panic!("no conflicts"),
        None,
    )
    .unwrap();
    assert!(matches!(result, Reviewed::Extracted(_)));
    assert_eq!(counts, [256, 261]);
    assert_eq!(
        fs::read(folder.path("result/Notes/plain")).unwrap(),
        b"plain"
    );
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
        None,
    )
}

/// Extract `selection` with a choice that `choose` makes once the members
/// are read. A review, for the items in the way, gets `on_conflict`.
fn choosing(
    snapshot: &ArchiveSnapshot,
    selection: &ExtractionSelection,
    output: &Path,
    placement: Placement,
    on_conflict: ConflictChoice,
    choose: &mut dyn FnMut(u64) -> Result<AppleDoubleChoice, ArchiveError>,
) -> Result<ExtractionReport, ArchiveError> {
    let chosen = std::cell::Cell::new(AppleDoubleChoice::default());
    let extracted = extract_archive_reviewed(
        snapshot,
        selection,
        output,
        &options(AppleDoubleChoice::default(), placement),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
        ReviewPoint::OnConflicts,
        &mut |_| {
            Ok(ReviewAnswer::Extract(ExtractionOptions {
                files: on_conflict,
                ..options(chosen.get(), placement)
            }))
        },
        Some(&mut |count| {
            let choice = choose(count)?;
            chosen.set(choice);
            Ok(choice)
        }),
    )?;
    match extracted {
        Reviewed::Extracted(report) => Ok(*report),
        Reviewed::Preview(preview) => panic!("a review nobody asked for: {preview:?}"),
    }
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
/// root cannot give a stage. No stage is made, and the archive is decoded
/// as before: the members in a pass of their own, then the extraction.
#[cfg(target_os = "macos")]
#[test]
fn a_destination_whose_group_a_stage_cannot_take_is_decoded_as_before() {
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
        let (report, passes) = {
            // Keep the stage on the destination volume with the user's group.
            // If TMPDIR is on another volume, /var/tmp can otherwise supply
            // a wheel-owned stage that needs no group change.
            let home = shared.path("stage-home");
            let _homes = Homes::at(&home);
            std::os::unix::fs::chown(&home, None, Some(rustix::process::getegid().as_raw()))
                .unwrap();
            decodes(|| extract(&open(&path), &output, &options))
        };
        let report = report.unwrap();
        assert_eq!(
            (passes, report.status),
            (2, ExtractionStatus::Completed),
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

/// Cancel while the read decodes the files on the way to the members
/// removes the stage, with a file it was writing, and writes nothing.
#[test]
fn cancel_during_the_read_removes_the_stage() {
    for kind in KINDS {
        let folder = Folder::new();
        let path = archive(&folder, kind);
        let output = folder.path("out");
        let stages = Stages::new(&folder, &output, Placement::NewDirectory);
        let cancel = CancellationToken::new();
        let result = extract_archive_with(
            &open(&path),
            &ExtractionSelection::All,
            &output,
            &options(AppleDoubleChoice::Skip, Placement::NewDirectory),
            &ExtractionLimits::default(),
            &cancel,
            &mut |progress| {
                if progress.phase == ExtractionPhase::ReadingMetadata && progress.bytes_written > 0
                {
                    cancel.cancel();
                }
            },
        );
        assert!(
            matches!(result, Err(ArchiveError::Cancelled)),
            "{kind:?}: {result:?}"
        );
        assert!(!output.exists());
        assert_eq!(stages.listed(), Vec::<String>::new());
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

/// In a solid RAR each file's window holds the files before it, so each
/// later file needs more. The held read refuses with the most that a file
/// the extraction reads needs, and that amount lets the extraction finish
/// in one decode without another refusal: the desktop asks once (#583).
#[test]
fn a_held_read_names_what_the_whole_extraction_needs() {
    let folder = Folder::new();
    let path = archive(&folder, Kind::Rar);
    let output = folder.path("out");
    let stages = Stages::new(&folder, &output, Placement::NewDirectory);
    let options = options(AppleDoubleChoice::Skip, Placement::NewDirectory);
    let run = |bytes| {
        let mut limits = ExtractionLimits::default();
        limits.stream.decoder_memory = DecoderMemory::Allowed(bytes);
        decodes(|| {
            extract_archive_with(
                &open(&path),
                &ExtractionSelection::All,
                &output,
                &options,
                &limits,
                &CancellationToken::new(),
                &mut |_| {},
            )
        })
    };
    // The large file alone fits.
    let (result, passes) = run(BIG as u64);
    let Err(ArchiveError::MemoryNeeded {
        needed,
        limit: MemoryLimit::Allowed { .. },
    }) = result
    else {
        panic!("{result:?}");
    };
    assert!(needed > BIG as u64, "{needed}");
    assert_eq!(passes, 0);
    assert!(!output.exists());
    assert_eq!(stages.listed(), Vec::<String>::new());

    let (result, passes) = run(needed);
    let report = result.unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
    assert_eq!(passes, 1);
    assert_eq!(fs::read(output.join("Notes/a.txt")).unwrap(), big());
    assert_eq!(
        fs::read(output.join("zz-after.txt")).unwrap(),
        b"after the members"
    );
}

/// A folder that passes its files access entries the stage does not get
/// would receive copies, which need room for each file twice. The read lets
/// its stage go, and the extraction decodes from the start, so each file
/// gets those entries as a file created there does.
#[cfg(windows)]
#[test]
fn a_folder_that_passes_other_access_is_decoded_as_before() {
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
        let (result, passes) = decodes(|| {
            reviewed(
                &open(&path),
                &output,
                &options,
                ReviewPoint::Always,
                &mut |_| {
                    assert_eq!(stages.staged().len(), 4, "{kind:?}");
                    Ok(ReviewAnswer::Extract(options.clone()))
                },
            )
        });
        let Ok(Reviewed::Extracted(report)) = result else {
            panic!("{kind:?}: {result:?}");
        };
        assert_eq!(
            (passes, report.status),
            (2, ExtractionStatus::Completed),
            "{kind:?}"
        );
        let placed = output.join("Notes/a.txt");
        assert_eq!(fs::read(&placed).unwrap(), big());
        fs::write(output.join("Notes/created"), b"created").unwrap();
        assert_eq!(
            access(&placed),
            access(&output.join("Notes/created")),
            "{kind:?}"
        );
        assert_eq!(stages.listed(), Vec::<String>::new());
    }
}

/// Sweep until `expected` stages are gone, and return how many went. A child
/// that another test of this process starts shares the locks closed here until
/// it runs its program, and a sweep leaves a stage whose lock is held (#782).
#[cfg(unix)]
fn sweep_until(holder: &cap_std::fs::Dir, expected: usize) -> usize {
    let mut removed = 0;
    for _ in 0..100 {
        removed += super::super::stage::sweep(holder);
        if removed >= expected {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    removed
}

/// A stage that a run left when it ended is removed by the next run that
/// stages in the same folder, with the files it held. One whose lock a run
/// holds, one that others may open, and one that holds anything else stay.
/// (A stage of another account stays too, by the same check of its owner
/// as of its mode; a test without root cannot make one.)
#[cfg(unix)]
#[test]
fn a_spool_left_by_an_ended_run_is_swept() {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let folder = Folder::new();
    fs::set_permissions(&folder.0, fs::Permissions::from_mode(0o700)).unwrap();
    let stage = |digit: char| {
        let path = folder.path(&format!(".arcforge-spool-{}", digit.to_string().repeat(32)));
        fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
        let dir = cap_std::fs::Dir::open_ambient_dir(&path, cap_std::ambient_authority()).unwrap();
        let lock = super::super::stage::lock_stage(&dir).unwrap();
        for number in 0..6 {
            fs::write(path.join(format!("{number}.part")), b"decoded").unwrap();
        }
        (path, lock)
    };
    let (left, _) = stage('0');
    let (held, lock) = stage('1');
    let (open, _) = stage('2');
    fs::set_permissions(&open, fs::Permissions::from_mode(0o755)).unwrap();
    let (other, _) = stage('3');
    fs::write(other.join("notes.txt"), b"mine").unwrap();
    let holder =
        cap_std::fs::Dir::open_ambient_dir(&folder.0, cap_std::ambient_authority()).unwrap();
    assert_eq!(sweep_until(&holder, 1), 1);
    assert!(!left.exists());
    assert_eq!(listed(&held).len(), 7);
    assert_eq!(listed(&open).len(), 7);
    assert_eq!(listed(&other).len(), 8);
    drop(lock);
    fs::set_permissions(&open, fs::Permissions::from_mode(0o700)).unwrap();
    fs::remove_file(other.join("notes.txt")).unwrap();
    assert_eq!(sweep_until(&holder, 3), 3);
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

/// A file large enough that decoding it twice shows, and small enough to
/// make archives of quickly.
fn large() -> Vec<u8> {
    big()[..256 * 1024].to_vec()
}

/// A solid archive of `items` in this order, a folder where the bytes are
/// `None`.
fn solid(folder: &Folder, kind: Kind, items: &[(&str, Option<Vec<u8>>)]) -> PathBuf {
    match kind {
        Kind::SevenZip => {
            let mut writer =
                sevenz_rust2::ArchiveWriter::new(std::io::Cursor::new(Vec::new())).unwrap();
            for (name, _) in items.iter().filter(|(_, bytes)| bytes.is_none()) {
                writer
                    .push_archive_entry::<&[u8]>(
                        sevenz_rust2::ArchiveEntry::new_directory(name),
                        None,
                    )
                    .unwrap();
            }
            let files: Vec<(&str, &Vec<u8>)> = items
                .iter()
                .filter_map(|(name, bytes)| Some((*name, bytes.as_ref()?)))
                .collect();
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
            let path = folder.path("made.7z");
            fs::write(&path, writer.finish().unwrap().into_inner()).unwrap();
            path
        }
        Kind::Rar => {
            let mut builder = rars::Builder::new(rars::ArchiveVersion::Rar50).solid(true);
            for (name, bytes) in items {
                let name = name.as_bytes().to_vec();
                match bytes {
                    Some(bytes) => builder.add_bytes(name, bytes.clone(), None, Some(0o644)),
                    None => builder.add_directory(name, None, Some(0o755)),
                }
                .unwrap();
            }
            let path = folder.path("made.rar");
            fs::write(&path, builder.to_bytes().unwrap()).unwrap();
            path
        }
    }
}

/// Opened afresh, without the checks [`open`] makes of the usual files.
fn open_made(path: &Path) -> ArchiveSnapshot {
    open_archive(
        path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap()
}

/// Extract `selection` from the archive at `path` into a new folder
/// `output` once with the read that keeps its decoder, and into `separate`
/// with the members read in a pass of their own first, and compare.
/// Returns the decodes of the first.
fn decoded_once_as_before(
    path: &Path,
    selection: impl Fn(&ArchiveSnapshot) -> ExtractionSelection,
    choice: AppleDoubleChoice,
    (output, separate): (&Path, &Path),
) -> u64 {
    let options = options(choice, Placement::NewDirectory);
    let extract = |snapshot: &ArchiveSnapshot, output: &Path| {
        extract_archive_with(
            snapshot,
            &selection(snapshot),
            output,
            &options,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap()
    };
    let (report, passes) = decodes(|| extract(&open_made(path), output));
    assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
    let snapshot = open_made(path);
    read_members(&snapshot);
    let expected = extract(&snapshot, separate);
    assert_eq!(tree(output), tree(separate), "{choice:?}");
    assert_eq!(summary(&report), summary(&expected), "{choice:?}");
    passes
}

/// A selected file stored after the members, in their solid block behind a
/// large file that is not selected: a pass of its own would decode the
/// large file for the member, and the extraction again for the file.
#[test]
fn a_selected_file_after_the_members_is_decoded_once() {
    for kind in KINDS {
        for choice in choices() {
            let folder = Folder::new();
            let path = solid(
                &folder,
                kind,
                &[
                    ("Notes/a.txt", Some(large())),
                    ("Notes/._b.txt", Some(member())),
                    ("Notes/b.txt", Some(b"b".to_vec())),
                ],
            );
            let passes = decoded_once_as_before(
                &path,
                |snapshot| ExtractionSelection::Entries(vec![id(snapshot, "Notes/b.txt")]),
                choice,
                (&folder.path("out"), &folder.path("separate")),
            );
            assert_eq!(passes, 1, "{kind:?} {choice:?}");
        }
    }
}

/// A selected folder whose `._` members follow a large file that is not
/// selected, in one solid block: nothing selected is decoded on the way to
/// the members, and the read still keeps its decoder for the files after
/// them.
#[test]
fn a_selected_folder_after_unselected_data_is_decoded_once() {
    for kind in KINDS {
        for choice in choices() {
            let folder = Folder::new();
            let path = solid(
                &folder,
                kind,
                &[
                    ("big.bin", Some(large())),
                    ("Notes", None),
                    ("Notes/._b.txt", Some(member())),
                    ("Notes/b.txt", Some(b"b".to_vec())),
                ],
            );
            let passes = decoded_once_as_before(
                &path,
                |snapshot| ExtractionSelection::Entries(vec![id(snapshot, "Notes")]),
                choice,
                (&folder.path("out"), &folder.path("separate")),
            );
            assert_eq!(passes, 1, "{kind:?} {choice:?}");
            assert_eq!(
                fs::read(folder.path("out/Notes/b.txt")).unwrap(),
                b"b",
                "{kind:?} {choice:?}"
            );
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "freebsd"))]
fn user_groups() -> std::collections::BTreeSet<u32> {
    let list = std::process::Command::new("id").arg("-G").output().unwrap();
    assert!(list.status.success());
    String::from_utf8_lossy(&list.stdout)
        .split_whitespace()
        .map(|g| g.parse().unwrap())
        .collect()
}

fn can_change_inherited_access() -> bool {
    #[cfg(any(target_os = "macos", target_os = "freebsd"))]
    if user_groups().len() < 2 {
        eprintln!("The group inheritance check needs two different groups");
        return false;
    }
    true
}

/// Make `folder` give the files created in it what a staged file does not
/// have: on macOS and FreeBSD another of the user's groups, on Linux a default ACL and
/// on Windows an access entry its files inherit.
fn refuse_moves(folder: &Path) {
    #[cfg(any(target_os = "macos", target_os = "freebsd"))]
    {
        use std::os::unix::fs::MetadataExt;
        let current = fs::metadata(folder).unwrap().gid();
        let other = user_groups()
            .into_iter()
            .find(|&group| group != current)
            .expect("the user has a second group");
        std::os::unix::fs::chown(folder, None, Some(other)).unwrap();
    }
    #[cfg(target_os = "linux")]
    {
        let mut acl = 2_u32.to_le_bytes().to_vec();
        for (tag, mode, id) in [
            (1_u16, 7_u16, u32::MAX), // user::rwx
            (2, 4, 65534),            // user:65534:r--
            (4, 5, u32::MAX),         // group::r-x
            (16, 5, u32::MAX),        // mask::r-x
            (32, 5, u32::MAX),        // other::r-x
        ] {
            acl.extend_from_slice(&tag.to_le_bytes());
            acl.extend_from_slice(&mode.to_le_bytes());
            acl.extend_from_slice(&id.to_le_bytes());
        }
        rustix::fs::setxattr(
            folder,
            "system.posix_acl_default",
            &acl,
            rustix::fs::XattrFlags::empty(),
        )
        .unwrap();
    }
    #[cfg(windows)]
    {
        // Read and run for the local Users group, on the files in it.
        let granted = std::process::Command::new("icacls")
            .arg(folder)
            .args(["/grant", "*S-1-5-32-545:(OI)(RX)"])
            .output()
            .unwrap();
        assert!(granted.status.success(), "{granted:?}");
    }
}

/// What the file at `path` got from its folder: its group on macOS or FreeBSD, its
/// access ACL on Linux, its access entries on Windows.
fn inherited(path: &Path) -> Vec<String> {
    #[cfg(any(target_os = "macos", target_os = "freebsd"))]
    {
        use std::os::unix::fs::MetadataExt;
        vec![fs::metadata(path).unwrap().gid().to_string()]
    }
    #[cfg(target_os = "linux")]
    {
        let mut value = vec![0; 256];
        match rustix::fs::getxattr(path, "system.posix_acl_access", &mut value[..]) {
            Ok(length) => vec![format!("{:?}", &value[..length])],
            Err(error) => vec![error.to_string()],
        }
    }
    #[cfg(windows)]
    {
        access(path)
    }
}

/// The space check counts a staged file as written only when it moves into
/// place. Where staged files would be copied, which needs room for each
/// twice, the read lets its stage go, and the extraction needs room for
/// every file, as before.
#[test]
fn the_space_check_counts_only_staged_files_that_move() {
    // zz-after.txt, the one file that is not staged.
    const UNSTAGED: u64 = 17;
    for kind in KINDS {
        for refused in [false, true] {
            if refused && !can_change_inherited_access() {
                continue;
            }
            let folder = Folder::new();
            let path = archive(&folder, kind);
            let output = folder.path("out");
            fs::create_dir_all(output.join("Notes")).unwrap();
            if refused {
                refuse_moves(&output.join("Notes"));
            }
            let stages = Stages::new(&folder, &output, Placement::ExistingDirectory);
            let options = options(AppleDoubleChoice::Skip, Placement::ExistingDirectory);
            let _space = test_space::set(1 << 50);
            let (result, passes) = decodes(|| {
                reviewed(
                    &open(&path),
                    &output,
                    &options,
                    ReviewPoint::Always,
                    &mut |_| {
                        // The staged files have taken their room now.
                        test_space::replace(crate::archive::FREE_SPACE_RESERVE + UNSTAGED + 1024);
                        Ok(ReviewAnswer::Extract(options.clone()))
                    },
                )
            });
            if refused {
                assert!(
                    matches!(result, Err(ArchiveError::InsufficientSpace { .. })),
                    "{kind:?}: {result:?}"
                );
                assert_eq!(listed(&output.join("Notes")), Vec::<String>::new());
            } else {
                let Ok(Reviewed::Extracted(report)) = result else {
                    panic!("{kind:?}: {result:?}");
                };
                assert_eq!(report.status, ExtractionStatus::Completed, "{kind:?}");
                assert_eq!(fs::read(output.join("Notes/a.txt")).unwrap(), big());
            }
            // The read and nothing more: a refused extraction decodes no
            // second time.
            assert_eq!(passes, 1, "{kind:?} {refused}");
            assert_eq!(stages.listed(), Vec::<String>::new());
        }
    }
}

/// A folder that changes after the check, so that a staged file would no
/// longer get by a rename what a file created there gets, receives a copy,
/// which gets it as the file the plain extraction writes.
#[test]
fn a_folder_changed_after_the_check_receives_a_copy() {
    if !can_change_inherited_access() {
        return;
    }
    for kind in KINDS {
        let folder = Folder::new();
        let path = archive(&folder, kind);
        let options = options(AppleDoubleChoice::Skip, Placement::ExistingDirectory);
        let output = folder.path("out");
        let notes = output.join("Notes");
        fs::create_dir_all(&notes).unwrap();
        let stages = Stages::new(&folder, &output, Placement::ExistingDirectory);
        let snapshot = open(&path);
        let a = id(&snapshot, "Notes/a.txt");
        let (report, passes) = decodes(|| {
            super::super::extract_impl(
                &snapshot,
                &ExtractionSelection::All,
                &output,
                &options,
                &ExtractionLimits::default(),
                &CancellationToken::new(),
                &mut |_| {},
                Some(&|stage| {
                    if matches!(stage, super::super::TestStage::BeforeEntry(entry) if entry == a) {
                        refuse_moves(&notes);
                    }
                    Ok(())
                }),
            )
        });
        let report = report.unwrap();
        assert_eq!(
            (passes, report.status),
            (1, ExtractionStatus::Completed),
            "{kind:?}"
        );
        assert_eq!(stages.listed(), Vec::<String>::new());
        // As the extraction writes a file into such a folder.
        let separate = folder.path("separate");
        fs::create_dir_all(separate.join("Notes")).unwrap();
        refuse_moves(&separate.join("Notes"));
        let snapshot = open(&path);
        read_members(&snapshot);
        let expected = extract_archive_with(
            &snapshot,
            &ExtractionSelection::All,
            &separate,
            &options,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(tree(&output), tree(&separate), "{kind:?}");
        assert_eq!(summary(&report), summary(&expected), "{kind:?}");
        assert_eq!(
            inherited(&notes.join("a.txt")),
            inherited(&separate.join("Notes/a.txt")),
            "{kind:?}"
        );
    }
}

/// With metadata preserved, the folders the extraction makes take a staged
/// file by rename as other folders do: the file placed is the one staged.
#[test]
fn staged_files_move_into_folders_made_with_their_metadata() {
    for kind in KINDS {
        let folder = Folder::new();
        let path = archive(&folder, kind);
        let output = folder.path("out");
        let stages = Stages::new(&folder, &output, Placement::NewDirectory);
        let options = ExtractionOptions {
            preserve_metadata: true,
            ..options(AppleDoubleChoice::Skip, Placement::NewDirectory)
        };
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
        assert_eq!(
            Some(identity(&output.join("Notes/a.txt"))),
            staged_big,
            "{kind:?}"
        );
        assert_eq!(stages.listed(), Vec::<String>::new());
    }
}

/// Make the RAR 5 archive at `path` record another checksum for the data
/// of `name`, as a damaged archive would.
fn damage_checksum(path: &Path, name: &str) {
    fn number(bytes: &[u8], at: &mut usize) -> u64 {
        let mut value = 0;
        for shift in (0..64).step_by(7) {
            let byte = bytes[*at];
            *at += 1;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                break;
            }
        }
        value
    }
    let mut bytes = fs::read(path).unwrap();
    // After the signature, each block is its header's CRC32, the header's
    // size, the header, and its data.
    let mut at = 8;
    loop {
        let start = at + 4;
        let mut cursor = start;
        let size = number(&bytes, &mut cursor) as usize;
        let end = cursor + size;
        let kind = number(&bytes, &mut cursor);
        let flags = number(&bytes, &mut cursor);
        if flags & 1 != 0 {
            number(&bytes, &mut cursor);
        }
        let data = if flags & 2 != 0 {
            number(&bytes, &mut cursor) as usize
        } else {
            0
        };
        assert_ne!(kind, 5, "{name} is in the archive");
        if kind == 2 {
            let file_flags = number(&bytes, &mut cursor);
            number(&bytes, &mut cursor);
            number(&bytes, &mut cursor);
            if file_flags & 2 != 0 {
                cursor += 4;
            }
            let checksum = cursor;
            assert_ne!(file_flags & 4, 0, "{name} has a checksum");
            cursor += 4;
            number(&bytes, &mut cursor);
            number(&bytes, &mut cursor);
            let length = number(&bytes, &mut cursor) as usize;
            if &bytes[cursor..cursor + length] == name.as_bytes() {
                bytes[checksum] ^= 0xff;
                let header = crc32fast::hash(&bytes[start..end]);
                bytes[at..start].copy_from_slice(&header.to_le_bytes());
                fs::write(path, bytes).unwrap();
                return;
            }
        }
        at = end + data;
    }
}

/// An entry that the read finds damaged ends the read with the files it
/// staged, as it would end a pass of its own, and the extraction reads and
/// reports the entry as before: a file stored before the members, or a
/// member.
#[test]
fn a_damaged_entry_in_the_read_is_extracted_as_before() {
    for name in ["Notes/plain", "__MACOSX/Notes/._a.txt"] {
        let folder = Folder::new();
        let path = archive(&folder, Kind::Rar);
        damage_checksum(&path, name);
        let output = folder.path("out");
        let stages = Stages::new(&folder, &output, Placement::NewDirectory);
        let options = options(AppleDoubleChoice::Skip, Placement::NewDirectory);
        let report = extract(&open(&path), &output, &options);
        assert_eq!(stages.listed(), Vec::<String>::new(), "{name}");
        let separate = folder.path("separate");
        let snapshot = open(&path);
        let ids: Vec<EntryId> = snapshot.entries.iter().map(|entry| entry.id).collect();
        let _ = check_apple_double(
            &snapshot,
            ids,
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &WorkProgressSink::default(),
        );
        let expected = extract(&snapshot, &separate, &options);
        let (report, expected) = (report.unwrap(), expected.unwrap());
        assert_eq!(report.status, ExtractionStatus::Completed, "{name}");
        // The member is not written anyway, so nothing is missing without it.
        assert_eq!(report.damage.is_some(), name == "Notes/plain", "{name}");
        assert_eq!(tree(&output), tree(&separate), "{name}");
        assert_eq!(summary(&report), summary(&expected), "{name}");
    }
}

/// RAR hard links, file copies and symbolic links stored between a large
/// file and the members: the read stages none of them, and the extraction
/// makes them from the file it wrote, as before, with one decode.
#[test]
fn rar_links_and_copies_before_the_members_are_decoded_once() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/rars/rar50/wild/hardlink.rar");
    let template = rars::ArchiveReader::read_owned(fs::read(fixture).unwrap())
        .unwrap()
        .members()
        .nth(1)
        .unwrap();
    for choice in choices() {
        let folder = Folder::new();
        let mut builder = rars::Builder::new(rars::ArchiveVersion::Rar50).solid(true);
        builder
            .add_bytes(b"Notes/a.txt".to_vec(), large(), None, Some(0o644))
            .unwrap();
        // A hard link (4) and a file copy (5) of the large file.
        for (name, kind) in [("Notes/hard.txt", 4), ("Notes/copy.txt", 5)] {
            let mut link = template.clone();
            link.meta.name = name.as_bytes().to_vec();
            link.meta.unpacked_size = large().len() as u64;
            let rars::ArchiveMemberDetail::Rar50Plus {
                redirection: Some(redirection),
                ..
            } = &mut link.detail
            else {
                panic!("a RAR 5 redirection");
            };
            redirection.redirection_type = kind;
            redirection.flags = 0;
            redirection.target_name = b"Notes/a.txt".to_vec();
            builder.add_archive_redirection(&link).unwrap();
        }
        builder
            .add_unix_symlink(
                b"Notes/sym.txt".to_vec(),
                b"a.txt".to_vec(),
                false,
                None,
                None,
            )
            .unwrap();
        for (name, bytes) in [
            ("__MACOSX/Notes/._a.txt", member()),
            ("zz-after.txt", b"after the members".to_vec()),
        ] {
            builder
                .add_bytes(name.as_bytes().to_vec(), bytes, None, Some(0o644))
                .unwrap();
        }
        let path = folder.path("links.rar");
        fs::write(&path, builder.to_bytes().unwrap()).unwrap();
        let output = folder.path("out");
        let passes = decoded_once_as_before(
            &path,
            |_| ExtractionSelection::All,
            choice,
            (&output, &folder.path("separate")),
        );
        assert_eq!(passes, 1, "{choice:?}");
        assert!(
            same_file::is_same_file(output.join("Notes/hard.txt"), output.join("Notes/a.txt"))
                .unwrap()
        );
        assert!(
            !same_file::is_same_file(output.join("Notes/copy.txt"), output.join("Notes/a.txt"))
                .unwrap()
        );
        assert_eq!(fs::read(output.join("Notes/copy.txt")).unwrap(), large());
    }
}

/// The user may choose what happens to the members once they are read and
/// counted (#1108). Whatever the choice is, the extraction goes on from
/// that read, and is the same as one that started with the choice.
#[test]
fn a_choice_made_after_the_read_goes_on_from_the_held_stream() {
    for kind in KINDS {
        let folder = Folder::new();
        let path = archive(&folder, kind);
        for &choice in AppleDoubleChoice::AVAILABLE {
            let output = folder.path(&format!("{choice:?}-chosen"));
            let mut counts = Vec::new();
            let (report, passes) = decodes(|| {
                choosing(
                    &open(&path),
                    &ExtractionSelection::All,
                    &output,
                    Placement::NewDirectory,
                    ConflictChoice::Stop,
                    &mut |count| {
                        counts.push(count);
                        assert!(!output.exists());
                        Ok(choice)
                    },
                )
                .unwrap()
            });
            // `._plain` is no AppleDouble file, so nothing is asked about it.
            assert_eq!((counts, passes), (vec![1], 1), "{kind:?} {choice:?}");
            let separate = folder.path(&format!("{choice:?}-separate"));
            let snapshot = open(&path);
            read_members(&snapshot);
            let expected = extract(
                &snapshot,
                &separate,
                &options(choice, Placement::NewDirectory),
            )
            .unwrap();
            assert_eq!(tree(&output), tree(&separate), "{kind:?} {choice:?}");
            assert_eq!(summary(&report), summary(&expected), "{kind:?} {choice:?}");
            assert_eq!(
                output.join("__MACOSX/Notes/._a.txt").exists(),
                choice == AppleDoubleChoice::Keep,
                "{kind:?} {choice:?}"
            );
        }
    }
}

/// Leave Out would need nothing more of the stream here, and Keep needs the
/// member, so the read is held until the choice is known.
#[test]
fn a_member_that_is_kept_after_the_question_is_not_decoded_again() {
    for kind in KINDS {
        let folder = Folder::new();
        let path = archive(&folder, kind);
        let output = folder.path("out");
        let (report, passes) = decodes(|| {
            let snapshot = open(&path);
            let member = id(&snapshot, "__MACOSX/Notes/._a.txt");
            choosing(
                &snapshot,
                &ExtractionSelection::Entries(vec![member]),
                &output,
                Placement::NewDirectory,
                ConflictChoice::Stop,
                &mut |_| Ok(AppleDoubleChoice::Keep),
            )
            .unwrap()
        });
        assert_eq!((report.files_written, passes), (1, 1), "{kind:?}");
        assert_eq!(
            fs::read(output.join("__MACOSX/Notes/._a.txt")).unwrap(),
            member()
        );
    }
}

#[test]
fn the_items_in_the_way_are_reviewed_after_the_choice_in_the_same_read() {
    for kind in KINDS {
        for &choice in AppleDoubleChoice::AVAILABLE {
            let folder = Folder::new();
            let path = archive(&folder, kind);
            let output = folder.path("out");
            existing(&output);
            let mut asked = 0;
            let (report, passes) = decodes(|| {
                choosing(
                    &open(&path),
                    &ExtractionSelection::All,
                    &output,
                    Placement::ExistingDirectory,
                    ConflictChoice::Replace,
                    &mut |_| {
                        asked += 1;
                        Ok(choice)
                    },
                )
                .unwrap()
            });
            assert_eq!((asked, passes), (1, 1), "{kind:?} {choice:?}");
            assert_eq!(report.replaced.len(), 2, "{kind:?} {choice:?}");
            assert_eq!(fs::read(output.join("Notes/a.txt")).unwrap(), big());
            assert_eq!(
                output.join("__MACOSX/Notes/._a.txt").exists(),
                choice == AppleDoubleChoice::Keep,
                "{kind:?} {choice:?}"
            );
        }
    }
}

#[test]
fn a_canceled_choice_writes_nothing_and_removes_the_stage() {
    for kind in KINDS {
        let folder = Folder::new();
        let path = archive(&folder, kind);
        let output = folder.path("out");
        let stages = Stages::new(&folder, &output, Placement::NewDirectory);
        let result = choosing(
            &open(&path),
            &ExtractionSelection::All,
            &output,
            Placement::NewDirectory,
            ConflictChoice::Stop,
            &mut |_| {
                assert_eq!(stages.staged(), waiting(), "{kind:?}");
                Err(ArchiveError::Cancelled)
            },
        );
        assert_eq!(result.unwrap_err(), ArchiveError::Cancelled, "{kind:?}");
        assert!(!output.exists());
        assert_eq!(stages.listed(), Vec::<String>::new());
    }
}

/// The choice is about the `._` files among the selected entries. A file
/// whose metadata was not selected has none, and neither has a `._` file
/// that is an ordinary one.
#[test]
fn a_selection_without_metadata_starts_at_once() {
    let folder = Folder::new();
    let path = archive(&folder, Kind::SevenZip);
    let choose = |name: &str, names: &[&str]| {
        let snapshot = open(&path);
        let ids = names.iter().map(|name| id(&snapshot, name)).collect();
        let mut counts = Vec::new();
        let report = choosing(
            &snapshot,
            &ExtractionSelection::Entries(ids),
            &folder.path(name),
            Placement::NewDirectory,
            ConflictChoice::Stop,
            &mut |count| {
                counts.push(count);
                Ok(AppleDoubleChoice::Keep)
            },
        )
        .unwrap();
        assert_eq!(report.status, ExtractionStatus::Completed, "{name}");
        (counts, report.apple_double.len())
    };
    // The default of the system applies: only macOS has a use for the member.
    let applied = usize::from(cfg!(target_os = "macos"));
    assert_eq!(choose("item", &["Notes/a.txt"]), (vec![], applied));
    assert_eq!(
        choose("ordinary", &["Notes/plain", "__MACOSX/Notes/._plain"]),
        (vec![], 0)
    );
    assert_eq!(
        choose("both", &["Notes/a.txt", "__MACOSX/Notes/._a.txt"]),
        (vec![1], 1)
    );
}
