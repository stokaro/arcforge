//! Files and folders from disk: plans, staged inputs and the saved entries.

use std::collections::BTreeMap;
use std::io::Read;
use std::time::SystemTime;

use super::*;

pub(super) fn no_edits<'a>(
    removed: &'a BTreeSet<EntryId>,
    files: &'a StagedFiles,
) -> ArchiveEdits<'a> {
    static RENAMED: Renames = Renames::new();
    static UTF8: Utf8Conversions = Utf8Conversions::new();
    static FOLDERS: NewFolders = NewFolders::new();
    ArchiveEdits {
        removed,
        renamed: &RENAMED,
        utf8: &UTF8,
        archive_comment: None,
        new_folders: &FOLDERS,
        files,
    }
}

/// A 0x5455 extra field holding a UTC modification time.
fn utc_time(seconds: u32) -> Vec<u8> {
    let mut extra = vec![0x55, 0x54, 5, 0, 1];
    extra.extend_from_slice(&seconds.to_le_bytes());
    extra
}

pub(super) fn timed(name: &[u8], data: &[u8], seconds: u32) -> EntryFixture {
    let mut entry = EntryFixture::stored(name, data);
    entry.extra = utc_time(seconds);
    entry
}

pub(super) fn write_file(path: &Path, data: &[u8], seconds: Option<u64>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
    if let Some(seconds) = seconds {
        set_modified(path, seconds);
    }
}

fn set_modified(path: &Path, seconds: u64) {
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_times(
            FileTimes::new().set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)),
        )
        .unwrap();
}

fn plan(
    source: &ArchiveSnapshot,
    sources: &[PathBuf],
    destination: &str,
    mode: UpdateMode,
) -> InputPlan {
    plan_inputs(
        source,
        no_edits(&BTreeSet::new(), &StagedFiles::new()),
        &InputRequest {
            sources,
            destination,
            mode,
            filter: None,
        },
        &InputLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap()
}

pub(super) fn save_plan(
    source: &ArchiveSnapshot,
    plan: &InputPlan,
    destination: &Path,
) -> Result<SavedArchive, ArchiveError> {
    let mut removed = BTreeSet::new();
    let mut files = StagedFiles::new();
    let mut new_folders = NewFolders::new();
    plan.stage(&mut removed, &mut files, &mut new_folders);
    save_archive(
        source,
        ArchiveEdits {
            new_folders: &new_folders,
            ..no_edits(&removed, &files)
        },
        SaveTarget::NewFile(destination),
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
}

/// Each planned path with its action name.
pub(super) fn actions(plan: &InputPlan) -> Vec<(String, String)> {
    plan.items
        .iter()
        .map(|item| {
            let action = match &item.action {
                InputAction::Add => "add".to_owned(),
                InputAction::Replace { .. } => "replace".to_owned(),
                InputAction::Merge => "merge".to_owned(),
                InputAction::Keep { reason } => format!("keep:{reason:?}"),
                InputAction::Delete { .. } => "delete".to_owned(),
                InputAction::Skip { reason } => format!("skip:{reason:?}"),
            };
            (item.path.clone(), action)
        })
        .collect()
}

#[test]
fn saving_zip_leaves_unavailable_disk_modification_times_unknown() {
    let original =
        TempArchive::new(&zip_fixture(&[timed(b"replace.txt", b"old", 1_700_000_000)], b"").bytes);
    let source = original.open();
    let disk = original.directory.join("disk");
    let replacement = disk.join("replace.txt");
    let folder = disk.join("Folder");
    write_file(&replacement, b"replacement", None);
    write_file(&folder.join("notes.txt"), b"notes", None);
    let plan = plan(&source, &[replacement, folder], "", UpdateMode::AddReplace);
    let mut removed = BTreeSet::new();
    let mut files = StagedFiles::new();
    let mut new_folders = NewFolders::new();
    plan.stage(&mut removed, &mut files, &mut new_folders);
    for input in files.added.values_mut().chain(files.replaced.values_mut()) {
        input.modified = None;
    }
    new_folders.insert(Arc::from("Authored/"));
    let destination = original.directory.join("saved.zip");
    let saved = save_archive(
        &source,
        ArchiveEdits {
            new_folders: &new_folders,
            ..no_edits(&removed, &files)
        },
        SaveTarget::NewFile(&destination),
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    for name in ["replace.txt", "Folder/", "Folder/notes.txt"] {
        let entry = saved
            .snapshot
            .entries
            .iter()
            .find(|entry| entry.name.display == name)
            .unwrap();
        assert_eq!(entry.modified_time, ModifiedTime::default(), "{name}");
    }
    assert!(saved.snapshot.entries.iter().any(
        |entry| entry.name.display == "Authored/" && entry.modified_time.dos_seconds.is_some()
    ));
    super::creation::assert_absent_dos_dates(
        &destination,
        &["replace.txt", "Folder/", "Folder/notes.txt"],
    );
    let mut zip = zip::ZipArchive::new(File::open(&destination).unwrap()).unwrap();
    let mut data = Vec::new();
    zip.by_name("replace.txt")
        .unwrap()
        .read_to_end(&mut data)
        .unwrap();
    assert_eq!(data, b"replacement");
}

#[test]
fn saved_zip_uses_the_times_reviewed_for_added_and_replaced_files() {
    use crate::archive::ZipInputTime;

    let fixture = zip_fixture(&[timed(b"replace.txt", b"old", 1_700_000_000)], b"");
    let original = TempArchive::new(&fixture.bytes);
    let source = original.open();
    let replacement = original.directory.join("disk/replace.txt");
    let addition = original.directory.join("disk/early.txt");
    write_file(&replacement, b"replacement", Some(7_258_118_400));
    write_file(&addition, b"early", Some(1_000));
    let plan = plan(
        &source,
        &[replacement, addition],
        "",
        UpdateMode::AddReplace,
    );
    let expected = [
        (
            "early.txt",
            ZipInputTime::Utc {
                utc_seconds: 1_000,
                has_dos_date: false,
            },
            ModifiedTime {
                utc_seconds: Some(1_000),
                // The first day of 1980, and the end of 2107 below.
                dos_seconds: Some(315_532_800),
            },
        ),
        (
            "replace.txt",
            ZipInputTime::Utc {
                utc_seconds: 7_258_118_400,
                has_dos_date: false,
            },
            ModifiedTime {
                utc_seconds: Some(7_258_118_400),
                dos_seconds: Some(4_354_819_198),
            },
        ),
    ];
    let destination = original.directory.join("saved.zip");
    let saved = save_plan(&source, &plan, &destination).unwrap();
    for (name, previewed, written) in expected {
        let item = plan.items.iter().find(|item| item.path == name).unwrap();
        assert_eq!(
            item.metadata().unwrap().modification_time,
            previewed,
            "{name}"
        );
        let entry = saved
            .snapshot
            .entries
            .iter()
            .find(|entry| entry.name.display == name)
            .unwrap();
        assert_eq!(entry.modified_time, written, "{name}");
    }
    let contents: BTreeMap<_, _> = independent_contents(&destination).into_iter().collect();
    assert_eq!(contents["early.txt"], b"early");
    assert_eq!(contents["replace.txt"], b"replacement");
    assert_eq!(fs::read(source.path()).unwrap(), fixture.bytes);
}

pub(super) fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected
        .iter()
        .map(|(path, action)| ((*path).to_owned(), (*action).to_owned()))
        .collect()
}

/// Read every file of a ZIP with the `zip` crate, which shares no parsing
/// or writing code with the provider.
pub(super) fn independent_contents(path: &Path) -> Vec<(String, Vec<u8>)> {
    let mut archive = zip::ZipArchive::new(File::open(path).unwrap()).unwrap();
    (0..archive.len())
        .map(|index| {
            let mut file = archive.by_index(index).unwrap();
            let mut data = Vec::new();
            file.read_to_end(&mut data).unwrap();
            (file.name().unwrap().into_owned(), data)
        })
        .collect()
}

pub(super) fn names(snapshot: &ArchiveSnapshot) -> Vec<&str> {
    snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.as_str())
        .collect()
}

#[test]
fn added_files_and_folders_are_written_after_the_retained_entries() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"docs/", b""),
            EntryFixture::stored(b"docs/guide.txt", b"guide"),
        ],
        b"",
    );
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let disk = archive.directory.join("disk");
    let compressible = b"line of text\n".repeat(400);
    // Bytes that deflate cannot shrink are stored.
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let noise = (0..4096)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 24) as u8
        })
        .collect::<Vec<_>>();
    write_file(&disk.join("reports/summary.txt"), &compressible, None);
    write_file(&disk.join("reports/noise.bin"), &noise, None);
    write_file(&disk.join("reports/empty.txt"), b"", None);
    fs::create_dir_all(disk.join("reports/empty folder")).unwrap();
    write_file(&disk.join("readme.md"), b"readme", None);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(
            disk.join("reports/summary.txt"),
            fs::Permissions::from_mode(0o640),
        )
        .unwrap();
        fs::set_permissions(
            disk.join("reports/empty folder"),
            fs::Permissions::from_mode(0o750),
        )
        .unwrap();
    }

    let plan = plan(
        &source,
        &[disk.join("reports"), disk.join("readme.md")],
        "docs",
        UpdateMode::AddReplace,
    );
    assert_eq!(
        actions(&plan),
        pairs(&[
            ("docs/reports/", "add"),
            ("docs/reports/empty folder/", "add"),
            ("docs/reports/empty.txt", "add"),
            ("docs/reports/noise.bin", "add"),
            ("docs/reports/summary.txt", "add"),
            ("docs/readme.md", "add"),
        ])
    );
    let destination = archive.directory.join("added.zip");
    let saved = save_plan(&source, &plan, &destination).unwrap();
    let mut independent = zip::ZipArchive::new(File::open(&destination).unwrap()).unwrap();
    for path in ["docs/reports/summary.txt", "docs/reports/empty folder/"] {
        let mode = plan
            .items
            .iter()
            .find(|item| item.path == path)
            .unwrap()
            .metadata()
            .unwrap()
            .disk_mode;
        assert_eq!(
            independent.by_name(path).unwrap().unix_mode().unwrap() & 0o7777,
            mode
        );
    }

    assert_eq!(
        (
            saved.report.files_added,
            saved.report.folders_added,
            saved.report.files_replaced,
            saved.report.entries_retained,
        ),
        (4, 2, 0, 2)
    );
    assert_eq!(
        names(&saved.snapshot),
        [
            "docs/",
            "docs/guide.txt",
            "docs/reports/",
            "docs/reports/empty folder/",
            "docs/readme.md",
            "docs/reports/empty.txt",
            "docs/reports/noise.bin",
            "docs/reports/summary.txt",
        ]
    );
    let method = |name: &str| {
        saved
            .snapshot
            .entries
            .iter()
            .find(|entry| entry.name.display == name)
            .map(|entry| {
                (
                    entry.compression_method,
                    entry.unix_mode.map(|mode| mode & 0o170000),
                )
            })
            .unwrap()
    };
    assert_eq!(method("docs/reports/summary.txt"), (8, Some(0o100000)));
    assert_eq!(method("docs/reports/noise.bin"), (0, Some(0o100000)));
    assert_eq!(method("docs/reports/empty.txt"), (0, Some(0o100000)));
    assert_eq!(method("docs/reports/"), (0, Some(0o040000)));

    let contents = independent_contents(&destination);
    let read = |name: &str| {
        contents
            .iter()
            .find(|(entry, _)| entry == name)
            .map(|(_, data)| data.as_slice())
            .unwrap()
    };
    assert_eq!(read("docs/reports/summary.txt"), compressible.as_slice());
    assert_eq!(read("docs/reports/noise.bin"), noise.as_slice());
    assert_eq!(read("docs/reports/empty.txt"), b"");
    assert_eq!(read("docs/readme.md"), b"readme");
    assert_eq!(read("docs/guide.txt"), b"guide");
    assert_eq!(fs::read(&archive.path).unwrap(), fixture.bytes);
}

#[test]
fn a_replaced_entry_keeps_its_place_name_and_comment() {
    let mut first = EntryFixture::stored(b"notes.txt", b"old notes");
    first.comment = b"keep this comment".to_vec();
    // An old time and owner describe the old content and are dropped.
    first.extra = utc_time(1_000_000_000);
    first
        .extra
        .extend_from_slice(&[0x75, 0x78, 11, 0, 1, 4, 232, 3, 0, 0, 4, 232, 3, 0, 0]);
    let fixture = zip_fixture(&[first, EntryFixture::stored(b"other.txt", b"other")], b"");
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let disk = archive.directory.join("disk");
    write_file(&disk.join("notes.txt"), b"new notes", Some(1_700_000_000));

    let plan = plan(
        &source,
        &[disk.join("notes.txt")],
        "",
        UpdateMode::AddReplace,
    );
    assert_eq!(actions(&plan), pairs(&[("notes.txt", "replace")]));
    let destination = archive.directory.join("replaced.zip");
    let saved = save_plan(&source, &plan, &destination).unwrap();
    assert_eq!(
        (saved.report.files_replaced, saved.report.files_added),
        (1, 0)
    );
    assert_eq!(names(&saved.snapshot), ["notes.txt", "other.txt"]);
    let entry = &saved.snapshot.entries[0];
    assert_eq!(entry.raw_comment_hex, hex(b"keep this comment"));
    assert_eq!(entry.raw_extra_hex, hex(&utc_time(1_700_000_000)));
    assert_eq!(entry.modified_time.utc_seconds, Some(1_700_000_000));
    assert_eq!(
        independent_contents(&destination),
        [
            ("notes.txt".to_owned(), b"new notes".to_vec()),
            ("other.txt".to_owned(), b"other".to_vec()),
        ]
    );
}

#[test]
fn save_refuses_a_permission_change_after_metadata_review() {
    let cases: &[bool] = if cfg!(unix) { &[false, true] } else { &[false] };
    for &directory in cases {
        let fixture = zip_fixture(&[EntryFixture::stored(b"a.txt", b"a")], b"");
        let archive = TempArchive::new(&fixture.bytes);
        let source = archive.open();
        let disk = archive.directory.join("reviewed");
        if directory {
            fs::create_dir(&disk).unwrap();
        } else {
            write_file(&disk, b"reviewed data", Some(1_700_000_000));
        }
        let plan = plan(
            &source,
            std::slice::from_ref(&disk),
            "",
            UpdateMode::AddReplace,
        );
        let mut removed = BTreeSet::new();
        let mut files = StagedFiles::new();
        let mut new_folders = NewFolders::new();
        plan.stage(&mut removed, &mut files, &mut new_folders);

        let permissions = fs::metadata(&disk).unwrap().permissions();
        assert!(!permissions.readonly());
        let mut changed = permissions.clone();
        changed.set_readonly(true);
        fs::set_permissions(&disk, changed).unwrap();
        let result = save_archive(
            &source,
            ArchiveEdits {
                new_folders: &new_folders,
                ..no_edits(&removed, &files)
            },
            SaveTarget::ReplaceSource,
            &StreamLimits::default(),
            &CancellationToken::new(),
        );
        fs::set_permissions(&disk, permissions).unwrap();

        let error = result.expect_err("the previewed permissions must remain valid");
        assert!(
            matches!(&error, ArchiveError::InputUnavailable { reason, .. } if reason.contains("permissions")),
            "{error}"
        );
        assert_eq!(fs::read(&archive.path).unwrap(), fixture.bytes);
    }
}

#[test]
fn a_file_changed_after_it_was_added_stops_the_save_and_writes_nothing() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"a.txt", b"a")], b"");
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let disk = archive.directory.join("disk");
    let file = disk.join("b.txt");
    write_file(&file, b"first", Some(1_700_000_000));
    let plan = plan(
        &source,
        std::slice::from_ref(&file),
        "",
        UpdateMode::AddReplace,
    );

    // Same length, later time.
    write_file(&file, b"other", Some(1_700_000_100));
    let destination = archive.directory.join("changed.zip");
    let error = save_plan(&source, &plan, &destination).unwrap_err();
    assert!(
        matches!(&error, ArchiveError::InputUnavailable { reason, .. } if reason.starts_with("changed after it was added")),
        "{error}"
    );
    assert!(!destination.exists());
    assert_eq!(fs::read(&archive.path).unwrap(), fixture.bytes);
    let leftovers = fs::read_dir(&archive.directory)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".arcforge-save-")
        })
        .count();
    assert_eq!(leftovers, 0);

    // Same time, other length.
    write_file(&file, b"longer text", Some(1_700_000_000));
    assert!(matches!(
        save_plan(&source, &plan, &destination),
        Err(ArchiveError::InputUnavailable { .. })
    ));
    fs::remove_file(&file).unwrap();
    let error = save_plan(&source, &plan, &destination).unwrap_err();
    assert!(
        matches!(&error, ArchiveError::InputUnavailable { reason, .. } if reason == "no longer exists"),
        "{error}"
    );
    assert!(!destination.exists());
}

/// macOS can write an attribute of its own into an added file while a save
/// reads it. The data is the same, so the save goes on; a write is a change,
/// also with the old modification time put back (#1054).
#[cfg(target_os = "macos")]
#[test]
fn a_status_change_while_an_added_file_is_read_is_no_change() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"a.txt", b"a")], b"");
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let file = archive.directory.join("added.txt");
    write_file(&file, b"added data", Some(1_700_000_000));
    let plan = plan(
        &source,
        std::slice::from_ref(&file),
        "",
        UpdateMode::AddReplace,
    );
    let mut files = StagedFiles::new();
    plan.stage(&mut BTreeSet::new(), &mut files, &mut NewFolders::new());
    let input = &files.added["added.txt"];
    let read_with = |change: &dyn Fn()| {
        let mut buffer = [0; 4];
        let mut opened = provider::VerifiedFile::open(input).unwrap();
        assert_eq!(opened.read(input, &mut buffer).unwrap(), 4);
        change();
        let mut total = 4;
        loop {
            match opened.read(input, &mut buffer)? {
                0 => return Ok(total),
                count => total += count,
            }
        }
    };
    for (how, change) in source::status_changes() {
        // The permissions go into the archive, so they were reviewed.
        if how != "permissions" {
            let read: Result<usize, ArchiveError> = read_with(&|| change(&file));
            assert_eq!(read, Ok(10), "{how}");
        }
    }
    let written = read_with(&|| rewrite_quietly(&file, 0, b"A"));
    assert!(
        matches!(written, Err(ArchiveError::InputUnavailable { .. })),
        "{written:?}"
    );
}

#[cfg(unix)]
#[test]
fn a_file_swapped_for_a_link_or_another_file_after_it_was_added_stops_the_save() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"a.txt", b"a")], b"");
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let disk = archive.directory.join("disk");
    let file = disk.join("b.txt");
    write_file(&file, b"same", Some(1_700_000_000));
    let plan = plan(
        &source,
        std::slice::from_ref(&file),
        "",
        UpdateMode::AddReplace,
    );
    let destination = archive.directory.join("swapped.zip");

    // Another file with the same length and time is still another file.
    let other = disk.join("other.txt");
    write_file(&other, b"same", Some(1_700_000_000));
    fs::rename(&other, &file).unwrap();
    let error = save_plan(&source, &plan, &destination).unwrap_err();
    assert!(
        matches!(&error, ArchiveError::InputUnavailable { reason, .. } if reason.starts_with("was replaced by another file")),
        "{error}"
    );

    // A link to a file is not followed.
    fs::remove_file(&file).unwrap();
    write_file(&other, b"same", Some(1_700_000_000));
    std::os::unix::fs::symlink(&other, &file).unwrap();
    assert!(matches!(
        save_plan(&source, &plan, &destination),
        Err(ArchiveError::InputUnavailable { .. })
    ));

    // A pipe is not opened, so the save does not wait for a writer.
    fs::remove_file(&file).unwrap();
    let made = std::process::Command::new("mkfifo")
        .arg(&file)
        .status()
        .unwrap();
    assert!(made.success());
    let error = save_plan(&source, &plan, &destination).unwrap_err();
    assert!(
        matches!(&error, ArchiveError::InputUnavailable { reason, .. } if reason == "is no longer a file"),
        "{error}"
    );
    assert!(!destination.exists());
    assert_eq!(fs::read(&archive.path).unwrap(), fixture.bytes);
}

#[test]
fn update_replaces_only_older_copies_and_a_tie_keeps_the_archive_copy() {
    let mut fixture = zip_fixture(
        &[
            timed(b"older.txt", b"archive", 1_700_000_000),
            timed(b"newer.txt", b"archive", 1_700_000_000),
            timed(b"tie.txt", b"archive", 1_700_000_000),
            EntryFixture::stored(b"untimed.txt", b"archive"),
            // Only the MS-DOS fields: 2024-01-01 00:00 in the local zone.
            EntryFixture::stored(b"local.txt", b"archive"),
            EntryFixture::stored(b"nearby.txt", b"archive"),
            EntryFixture::stored(b"behind.txt", b"archive"),
        ],
        b"",
    );
    // An MS-DOS date of 0 is no date.
    let local = fixture.data_offsets[3] - 30 - b"untimed.txt".len();
    let central = fixture.central_headers[3];
    fixture.bytes[local + 12..local + 14].fill(0);
    fixture.bytes[central + 14..central + 16].fill(0);
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let disk = archive.directory.join("disk");
    write_file(&disk.join("older.txt"), b"disk", Some(1_700_000_100));
    write_file(&disk.join("newer.txt"), b"disk", Some(1_699_999_000));
    // Within the two-second precision of MS-DOS times.
    write_file(&disk.join("tie.txt"), b"disk", Some(1_700_000_002));
    write_file(&disk.join("untimed.txt"), b"disk", Some(1_700_000_000));
    // A day after the archive's local time in any zone.
    write_file(&disk.join("local.txt"), b"disk", Some(1_704_200_000));
    // 2024-01-01 06:00 UTC is before or after the archive's time, depending
    // on the zone it was made in.
    write_file(&disk.join("nearby.txt"), b"disk", Some(1_704_088_800));
    // Older than the archive's local time in any zone.
    write_file(&disk.join("behind.txt"), b"disk", Some(1_704_000_000));
    write_file(&disk.join("new.txt"), b"disk", Some(1_700_000_000));
    let sources = [
        "older.txt",
        "newer.txt",
        "tie.txt",
        "untimed.txt",
        "local.txt",
        "nearby.txt",
        "behind.txt",
        "new.txt",
    ]
    .map(|name| disk.join(name));

    let update = plan(&source, &sources, "", UpdateMode::UpdateNewer);
    assert_eq!(
        actions(&update),
        pairs(&[
            ("older.txt", "replace"),
            ("newer.txt", "keep:NotNewer"),
            ("tie.txt", "keep:NotNewer"),
            ("untimed.txt", "keep:TimeUnknown"),
            ("local.txt", "replace"),
            ("nearby.txt", "keep:TimeUnknown"),
            ("behind.txt", "keep:NotNewer"),
            ("new.txt", "add"),
        ])
    );
    let freshen = plan(&source, &sources, "", UpdateMode::Freshen);
    assert_eq!(
        actions(&freshen),
        pairs(&[
            ("older.txt", "replace"),
            ("newer.txt", "keep:NotNewer"),
            ("tie.txt", "keep:NotNewer"),
            ("untimed.txt", "keep:TimeUnknown"),
            ("local.txt", "replace"),
            ("nearby.txt", "keep:TimeUnknown"),
            ("behind.txt", "keep:NotNewer"),
            ("new.txt", "skip:NotInArchive"),
        ])
    );
    assert!(!freshen.problems().any(|_| true));
    let add = plan(&source, &sources, "", UpdateMode::AddReplace);
    assert_eq!(add.summary().replaced, 7);

    let destination = archive.directory.join("updated.zip");
    let saved = save_plan(&source, &update, &destination).unwrap();
    assert_eq!(
        (saved.report.files_replaced, saved.report.files_added),
        (2, 1)
    );
    let contents = independent_contents(&destination);
    assert_eq!(contents[0], ("older.txt".to_owned(), b"disk".to_vec()));
    assert_eq!(contents[1], ("newer.txt".to_owned(), b"archive".to_vec()));
}

#[test]
fn synchronize_deletes_only_inside_its_folder() {
    let fixture = zip_fixture(
        &[
            timed(b"site/index.html", b"same", 1_700_000_000),
            timed(b"site/old.html", b"gone", 1_700_000_000),
            timed(b"site/css/old.css", b"gone", 1_700_000_000),
            timed(b"other/keep.txt", b"keep", 1_700_000_000),
            timed(b"top.txt", b"keep", 1_700_000_000),
        ],
        b"",
    );
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let disk = archive.directory.join("disk/site");
    write_file(&disk.join("index.html"), b"same", Some(1_700_000_000));
    write_file(&disk.join("new.html"), b"new", Some(1_700_000_000));
    fs::create_dir_all(disk.join("css")).unwrap();

    let plan = plan(
        &source,
        std::slice::from_ref(&disk),
        "site",
        UpdateMode::Synchronize,
    );
    assert_eq!(plan.scope.as_deref(), Some("site/"));
    let mut deleted = actions(&plan)
        .into_iter()
        .filter(|(_, action)| action == "delete")
        .map(|(path, _)| path)
        .collect::<Vec<_>>();
    deleted.sort();
    assert_eq!(deleted, ["site/css/old.css", "site/old.html"]);
    let destination = archive.directory.join("synced.zip");
    let saved = save_plan(&source, &plan, &destination).unwrap();
    assert_eq!(saved.report.entries_removed, 2);
    let mut kept = names(&saved.snapshot);
    kept.sort_unstable();
    assert_eq!(
        kept,
        [
            "other/keep.txt",
            "site/index.html",
            "site/new.html",
            "top.txt"
        ]
    );
}

#[test]
fn inputs_that_cannot_be_added_are_problems_and_policy_skips_are_not() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"Readme.txt", b"r"),
            EntryFixture::stored(b"data/", b""),
        ],
        b"",
    );
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let disk = archive.directory.join("disk");
    write_file(&disk.join("readme.txt"), b"case", None);
    write_file(&disk.join("data"), b"a file where a folder is", None);
    write_file(&disk.join("one/same.txt"), b"1", None);
    write_file(&disk.join("two/same.txt"), b"2", None);
    write_file(&disk.join("ok.txt"), b"ok", None);
    let missing = disk.join("missing.txt");

    let plan = plan(
        &source,
        &[
            disk.join("readme.txt"),
            disk.join("data"),
            disk.join("one/same.txt"),
            disk.join("two/same.txt"),
            missing,
            disk.join("ok.txt"),
        ],
        "",
        UpdateMode::AddReplace,
    );
    let problems = plan
        .problems()
        .map(|item| match &item.action {
            InputAction::Skip { reason } => format!("{reason:?}"),
            _ => unreachable!(),
        })
        .collect::<Vec<_>>();
    assert_eq!(
        problems,
        [
            "DifferentSpelling { existing: \"Readme.txt\" }",
            "FolderInTheWay",
            // Neither of two inputs with one archive name is added.
            "Duplicate",
            "Duplicate",
            "Missing",
        ]
    );
    assert_eq!(plan.summary().added, 1);
}

#[cfg(unix)]
#[test]
fn links_and_unreadable_folders_are_reported_and_not_followed() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = zip_fixture(&[EntryFixture::stored(b"a.txt", b"a")], b"");
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let disk = archive.directory.join("disk");
    write_file(&disk.join("in/file.txt"), b"f", None);
    std::os::unix::fs::symlink("/etc", disk.join("in/etc")).unwrap();
    fs::create_dir_all(disk.join("in/locked")).unwrap();
    fs::set_permissions(disk.join("in/locked"), fs::Permissions::from_mode(0o000)).unwrap();
    let readable = fs::read_dir(disk.join("in/locked")).is_ok();

    let plan = plan(&source, &[disk.join("in")], "", UpdateMode::AddReplace);
    fs::set_permissions(disk.join("in/locked"), fs::Permissions::from_mode(0o755)).unwrap();
    let found = actions(&plan);
    assert!(
        found.contains(&("in/etc".to_owned(), "skip:Link".to_owned())),
        "{found:?}"
    );
    assert!(found.contains(&("in/file.txt".to_owned(), "add".to_owned())));
    // A process that can read anything, such as root, sees the folder.
    if !readable {
        assert!(
            found
                .iter()
                .any(|(path, action)| path == "in/locked/" && action.starts_with("skip:Unreadable")),
            "{found:?}"
        );
    }
}

#[test]
fn a_staged_path_that_exists_or_lacks_a_folder_parent_is_refused_at_save() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"docs/", b""),
            EntryFixture::stored(b"file.txt", b"f"),
        ],
        b"",
    );
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let disk = archive.directory.join("disk");
    write_file(&disk.join("x.txt"), b"x", None);
    let staged = plan(&source, &[disk.join("x.txt")], "", UpdateMode::AddReplace);
    let mut files = StagedFiles::new();
    staged.stage(&mut BTreeSet::new(), &mut files, &mut NewFolders::new());
    let input = files.added.values().next().unwrap().clone();
    let destination = archive.directory.join("refused.zip");
    for path in ["DOCS", "file.txt/x.txt", "Docs/x.txt", "../x.txt"] {
        let files = StagedFiles {
            added: BTreeMap::from([(Arc::from(path), input.clone())]),
            ..StagedFiles::new()
        };
        let result = save_archive(
            &source,
            no_edits(&BTreeSet::new(), &files),
            SaveTarget::NewFile(&destination),
            &StreamLimits::default(),
            &CancellationToken::new(),
        );
        assert!(
            matches!(result, Err(ArchiveError::Unsupported(_))),
            "{path}: {result:?}"
        );
    }
    assert!(!destination.exists());
}

#[test]
fn added_files_follow_their_folder_and_move_or_rename_like_entries() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"docs/", b""),
            EntryFixture::stored(b"docs/a.txt", b"a"),
            EntryFixture::stored(b"archive/", b""),
        ],
        b"",
    );
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let disk = archive.directory.join("disk");
    write_file(&disk.join("b.txt"), b"b", None);
    let staged = plan(
        &source,
        &[disk.join("b.txt")],
        "docs",
        UpdateMode::AddReplace,
    );
    let mut files = StagedFiles::new();
    staged.stage(&mut BTreeSet::new(), &mut files, &mut NewFolders::new());
    let removed = BTreeSet::new();
    let cancel = CancellationToken::new();
    let added = |files: &StagedFiles| {
        files
            .added
            .keys()
            .map(|path| path.to_string())
            .collect::<Vec<_>>()
    };

    let moved = plan_move(
        &source,
        no_edits(&removed, &files),
        &[RenameTarget::Folder("docs")],
        "archive",
        &cancel,
    )
    .unwrap();
    assert_eq!(added(&moved.files), ["archive/docs/b.txt"]);
    let renamed = plan_rename_with_edits(
        &source,
        no_edits(&removed, &files),
        RenameTarget::Folder("docs"),
        "papers",
        &cancel,
    )
    .unwrap();
    assert_eq!(added(&renamed.files), ["papers/b.txt"]);

    // The added file itself.
    let renamed = plan_rename_with_edits(
        &source,
        no_edits(&removed, &files),
        RenameTarget::Staged("docs/b.txt"),
        "c.txt",
        &cancel,
    )
    .unwrap();
    assert!(renamed.renamed.is_empty());
    assert_eq!(added(&renamed.files), ["docs/c.txt"]);
    let moved = plan_move(
        &source,
        no_edits(&removed, &files),
        &[RenameTarget::Staged("docs/b.txt")],
        "",
        &cancel,
    )
    .unwrap();
    assert_eq!(added(&moved.files), ["b.txt"]);
    // Onto an existing name, in any case.
    let taken = plan_rename_with_edits(
        &source,
        no_edits(&removed, &files),
        RenameTarget::Staged("docs/b.txt"),
        "A.txt",
        &cancel,
    );
    assert!(
        matches!(&taken, Err(ArchiveError::Unsupported(message)) if message.contains("already exists")),
        "{taken:?}"
    );

    // The moved file is saved at its new path.
    let destination = archive.directory.join("moved.zip");
    let saved = save_archive(
        &source,
        no_edits(&removed, &moved.files),
        SaveTarget::NewFile(&destination),
        &StreamLimits::default(),
        &cancel,
    )
    .unwrap();
    assert_eq!(
        names(&saved.snapshot),
        ["docs/", "docs/a.txt", "archive/", "b.txt"]
    );
}

#[test]
fn a_file_above_the_save_limit_is_skipped_as_a_problem() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"a.txt", b"a")], b"");
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let disk = archive.directory.join("disk");
    write_file(&disk.join("big.bin"), &[1; 20], None);
    write_file(&disk.join("small.bin"), &[1; 10], None);
    let limits = InputLimits {
        max_file_bytes: 10,
        ..InputLimits::default()
    };
    let plan = plan_inputs(
        &source,
        no_edits(&BTreeSet::new(), &StagedFiles::new()),
        &InputRequest {
            sources: &[disk.join("big.bin"), disk.join("small.bin")],
            destination: "",
            mode: UpdateMode::AddReplace,
            filter: None,
        },
        &limits,
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(
        actions(&plan),
        pairs(&[
            ("big.bin", "skip:TooLarge { limit: 10 }"),
            ("small.bin", "add")
        ])
    );
    assert_eq!(plan.problems().count(), 1);
    assert_eq!(
        InputSkip::TooLarge { limit: 1 << 30 }.to_string(),
        "is larger than 1 GiB, the most one save adds as a file"
    );
    assert_eq!(InputLimits::default().max_file_bytes, 1 << 30);
}

#[test]
fn replacement_plan_refuses_entry_flags_the_writer_cannot_preserve() {
    for (central_flags, expected) in [(1 << 14, "ZIP flags"), (0, "flags, method, or timestamp")] {
        check_replacement_flag_review(central_flags, expected);
    }
}

fn check_replacement_flag_review(central_flags: u16, expected: &str) {
    let mut entry = EntryFixture::stored(b"note.txt", b"old payload");
    entry.flags = 1 << 14;
    let mut fixture = zip_fixture(&[entry], b"");
    let flag_start = fixture.central_headers[0] + 8;
    fixture.bytes[flag_start..flag_start + 2].copy_from_slice(&central_flags.to_le_bytes());
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let input = archive.directory.join("disk/note.txt");
    write_file(&input, b"new payload", None);
    let cancel = CancellationToken::new();
    let removed = BTreeSet::new();
    let destination = archive.directory.join("saved.zip");
    let mut files = StagedFiles::new();
    files
        .replaced
        .insert(0, StagedInput::new_for_test(input.clone()));
    let save_error = save_archive(
        &source,
        no_edits(&removed, &files),
        SaveTarget::NewFile(&destination),
        &StreamLimits::default(),
        &cancel,
    )
    .expect_err("the writer cannot preserve the entry's ZIP flags");
    assert!(save_error.to_string().contains(expected), "{save_error}");
    assert!(!destination.exists());
    assert_eq!(fs::read(&archive.path).unwrap(), fixture.bytes);

    let error = plan_inputs(
        &source,
        no_edits(&removed, &StagedFiles::new()),
        &InputRequest {
            sources: &[input],
            destination: "",
            mode: UpdateMode::AddReplace,
            filter: None,
        },
        &InputLimits::default(),
        &cancel,
    )
    .expect_err("review must refuse the same unsupported replacement");
    assert_eq!(error.to_string(), save_error.to_string());
}

#[test]
fn replacement_plan_previews_loss_of_old_metadata_and_the_written_permissions() {
    let mut entry = timed(b"note.txt", b"old", 1_600_000_000);
    entry.local_extra = Some(utc_time(1_600_000_000));
    // Info-ZIP New Unix field, with one-byte user and group IDs.
    entry
        .extra
        .extend_from_slice(&[0x75, 0x78, 5, 0, 1, 1, 100, 1, 101]);
    entry.comment = b"Retain this comment".to_vec();
    let mut fixture = zip_fixture(&[entry], b"");
    let central = fixture.central_headers[0];
    fixture.bytes[central + 4..central + 6].copy_from_slice(&0x0014_u16.to_le_bytes());
    fixture.bytes[central + 38..central + 42].copy_from_slice(&0x20_u32.to_le_bytes());
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let replacement = archive.directory.join("disk/note.txt");
    write_file(&replacement, b"new payload", Some(1_700_000_000));
    let mut permissions = fs::metadata(&replacement).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&replacement, permissions).unwrap();
    let plan = plan(
        &source,
        std::slice::from_ref(&replacement),
        "",
        UpdateMode::AddReplace,
    );
    let reviewed = plan.items[0].metadata_description().unwrap();
    assert!(reviewed.contains("Sets the read-only flag"), "{reviewed}");
    assert!(
        reviewed.contains("local ZIP fields extended times (0x5455)"),
        "{reviewed}"
    );
    assert!(reviewed.contains("Unix ownership (0x7875)"), "{reviewed}");
    let plan_json = serde_json::to_value(&plan).unwrap();
    assert_eq!(plan_json["items"][0]["action"], "replace");
    assert_eq!(
        plan_json["items"][0]["replacement_metadata"],
        serde_json::json!({
            "permissions": {"action": "read_only_flag", "read_only": true},
            "discarded_local_extra_fields": [0x5455],
            "discarded_central_extra_fields": [0x5455, 0x7875]
        })
    );

    let destination = archive.directory.join("saved.zip");
    let saved = save_plan(&source, &plan, &destination).unwrap();
    let entry = saved.snapshot.entry(0).unwrap();
    assert_eq!(entry.raw_local_extra_hex, "555405000100f15365");
    assert_eq!(entry.raw_extra_hex, entry.raw_local_extra_hex);
    assert_eq!(
        entry.raw_comment_hex,
        "52657461696e207468697320636f6d6d656e74"
    );
    let bytes = fs::read(&destination).unwrap();
    let central = bytes
        .windows(4)
        .position(|sig| sig == b"PK\x01\x02")
        .unwrap();
    assert_eq!(bytes[central + 38..central + 42], 0x21_u32.to_le_bytes());
    assert_eq!(independent_contents(&destination)[0].1, b"new payload");
    assert_eq!(fs::read(source.path()).unwrap(), fixture.bytes);
    let mut permissions = fs::metadata(&replacement).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    fs::set_permissions(replacement, permissions).unwrap();
}

#[test]
fn a_replaced_entry_with_a_legacy_name_keeps_the_system_that_made_it() {
    // A name in a DOS code page, made on FAT, with the archive attribute.
    let mut fixture = zip_fixture(
        &[EntryFixture::stored(
            b"\x8f\xe0\xa8\xa2\xa5\xe2.txt",
            b"old",
        )],
        b"",
    );
    let central = fixture.central_headers[0];
    fixture.bytes[central + 4..central + 6].copy_from_slice(&0x0014_u16.to_le_bytes());
    fixture.bytes[central + 38..central + 42].copy_from_slice(&0x20_u32.to_le_bytes());
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let entry = &source.entries[0];
    let disk = archive.directory.join("disk");
    let file = disk.join("new.txt");
    write_file(&file, b"new content", Some(1_700_000_000));
    let mut permissions = fs::metadata(&file).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&file, permissions).unwrap();
    let mut files = StagedFiles::new();
    files
        .replaced
        .insert(entry.id, StagedInput::new_for_test(file.clone()));
    let destination = archive.directory.join("legacy.zip");
    save_archive(
        &source,
        no_edits(&BTreeSet::new(), &files),
        SaveTarget::NewFile(&destination),
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let mut permissions = fs::metadata(&file).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    fs::set_permissions(&file, permissions).unwrap();

    let bytes = fs::read(&destination).unwrap();
    let central = bytes
        .windows(4)
        .position(|window| window == b"PK\x01\x02")
        .unwrap();
    assert_eq!(&bytes[central + 4..central + 6], &0x0014_u16.to_le_bytes());
    // The archive attribute stays and the read-only attribute is set.
    assert_eq!(&bytes[central + 38..central + 42], &0x21_u32.to_le_bytes());
    assert_eq!(
        &bytes[central + 46..central + 56],
        b"\x8f\xe0\xa8\xa2\xa5\xe2.txt"
    );
}

#[test]
fn a_new_destination_folder_is_not_planned_when_nothing_goes_into_it() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"a.txt", b"a")], b"");
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let missing = archive.directory.join("missing.txt");
    let empty = plan(
        &source,
        std::slice::from_ref(&missing),
        "new",
        UpdateMode::AddReplace,
    );
    assert_eq!(
        actions(&empty),
        pairs(&[("new/missing.txt", "skip:Missing")])
    );
    assert!(!empty.changes_archive());

    let present = archive.directory.join("present.txt");
    write_file(&present, b"p", None);
    let filled = plan(&source, &[missing, present], "new", UpdateMode::AddReplace);
    assert_eq!(
        actions(&filled),
        pairs(&[
            ("new/", "add"),
            ("new/missing.txt", "skip:Missing"),
            ("new/present.txt", "add")
        ])
    );
}

#[test]
fn add_and_synchronize_apply_the_item_budget_to_directory_contents() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"existing.txt", b"old")], b"");
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let disk = archive.directory.join("disk");
    write_file(&disk.join("left.txt"), b"left", None);
    write_file(&disk.join("right.txt"), b"right", None);

    for (mode, minimum_items) in [(UpdateMode::AddReplace, 3), (UpdateMode::Synchronize, 2)] {
        let sources = [disk.clone()];
        let request = InputRequest {
            sources: &sources,
            destination: "",
            mode,
            filter: None,
        };
        let plan = |max_items| {
            plan_inputs(
                &source,
                no_edits(&BTreeSet::new(), &StagedFiles::new()),
                &request,
                &InputLimits {
                    max_items,
                    ..InputLimits::default()
                },
                &CancellationToken::new(),
            )
        };

        assert!(matches!(
            plan(minimum_items - 1),
            Err(ArchiveError::LimitExceeded(_))
        ));
        assert_eq!(plan(minimum_items).unwrap().summary().added, minimum_items);
    }
}

#[test]
fn new_archive_input_plan_needs_no_archive_and_accepts_empty_inputs() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"fixture.txt", b"old")], b"");
    let scratch = TempArchive::new(&fixture.bytes);
    let inputs = scratch.directory.join("inputs");
    let file = inputs.join("notes.txt");
    write_file(&file, b"notes", None);
    let empty = inputs.join("empty");
    fs::create_dir(&empty).unwrap();
    let limits = InputLimits::default();
    let cancel = CancellationToken::new();

    let plan = plan_new_archive_inputs(&[file, empty], &limits, &cancel).unwrap();
    assert_eq!(
        actions(plan.preview()),
        pairs(&[("empty/", "add"), ("notes.txt", "add")])
    );
    assert_eq!(plan.preview().summary().bytes, 5);
    assert!(
        plan_new_archive_inputs(&[], &limits, &cancel)
            .unwrap()
            .preview()
            .items
            .is_empty()
    );
}

#[test]
fn new_archive_input_plan_exposes_ambiguous_output_names() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"fixture.txt", b"old")], b"");
    let scratch = TempArchive::new(&fixture.bytes);
    let left = scratch.directory.join("left/same.txt");
    let right = scratch.directory.join("right/SAME.txt");
    write_file(&left, b"left", None);
    write_file(&right, b"right", None);
    let plan = plan_new_archive_inputs(
        &[left, right],
        &InputLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    // Both are packed, and a line says where only one of them can exist.
    assert_eq!(plan.preview().summary().problems, 0);
    assert_eq!(plan.preview().summary().added, 2);
    let warnings = plan.preview().warnings();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("differ only in upper and lower case"));
}

#[test]
fn synchronizing_replaces_and_removes_staged_archive_copies_in_scope() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"origin.txt", b"original")], b"");
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let disk = archive.directory.join("disk");
    write_file(&disk.join("replace.txt"), b"new content", None);
    let mut files = StagedFiles {
        copied: std::collections::BTreeMap::from([
            (Arc::from("scope/replace.txt"), 0),
            (Arc::from("scope/remove.txt"), 0),
            (Arc::from("outside.txt"), 0),
        ]),
        ..StagedFiles::new()
    };
    let mut removed = BTreeSet::new();
    let mut folders = NewFolders::new();
    let plan = plan_inputs(
        &source,
        no_edits(&removed, &files),
        &InputRequest {
            sources: &[disk],
            destination: "scope",
            mode: UpdateMode::Synchronize,
            filter: None,
        },
        &InputLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(
        actions(&plan),
        pairs(&[
            ("scope/replace.txt", "replace"),
            ("scope/remove.txt", "delete")
        ])
    );
    plan.stage(&mut removed, &mut files, &mut folders);
    assert_eq!(
        files.copied,
        std::collections::BTreeMap::from([(Arc::from("outside.txt"), 0)])
    );
    assert!(files.added.contains_key("scope/replace.txt"));
    assert!(removed.is_empty());
}

#[test]
fn synchronize_refuses_different_stored_spellings_of_one_folder() {
    let mut composed = EntryFixture::stored("Café/nfc.txt".as_bytes(), b"one");
    let mut decomposed = EntryFixture::stored("Cafe\u{301}/nfd.txt".as_bytes(), b"two");
    composed.flags = 0x0800;
    decomposed.flags = 0x0800;
    let fixture = zip_fixture(&[composed, decomposed], b"");
    let archive = TempArchive::new(&fixture.bytes);
    let disk = archive.directory.join("empty");
    fs::create_dir(&disk).unwrap();
    let source = archive.open();
    for spelling in ["Café", "Cafe\u{301}"] {
        let result = plan_inputs(
            &source,
            no_edits(&BTreeSet::new(), &StagedFiles::new()),
            &InputRequest {
                sources: std::slice::from_ref(&disk),
                destination: spelling,
                mode: UpdateMode::Synchronize,
                filter: None,
            },
            &InputLimits::default(),
            &CancellationToken::new(),
        );
        assert!(
            matches!(result, Err(ArchiveError::Unsupported(reason)) if reason.contains("several spellings"))
        );
    }

    let child = disk.join("Café");
    write_file(&child.join("disk.txt"), b"new", None);
    let add = plan(&source, &[child], "", UpdateMode::AddReplace);
    assert_eq!(actions(&add), pairs(&[("Café/", "skip:AmbiguousFolder")]));
    let sync = plan(&source, &[disk], "", UpdateMode::Synchronize);
    assert_eq!(
        actions(&sync),
        pairs(&[
            ("Café/", "skip:AmbiguousFolder"),
            ("Cafe\u{301}/nfd.txt", "keep:NotCompared"),
            ("Café/nfc.txt", "keep:NotCompared"),
        ])
    );
    assert_eq!(fs::read(&archive.path).unwrap(), fixture.bytes);
}

#[test]
fn synchronize_keeps_the_stored_spelling_of_a_unique_normalized_folder() {
    let mut decomposed = EntryFixture::stored("Cafe\u{301}/old.txt".as_bytes(), b"old");
    decomposed.flags = 0x0800;
    let fixture = zip_fixture(&[decomposed], b"");
    let archive = TempArchive::new(&fixture.bytes);
    let disk = archive.directory.join("disk");
    write_file(&disk.join("new.txt"), b"new", None);
    let source = archive.open();
    let plan = plan(&source, &[disk], "Café", UpdateMode::Synchronize);
    assert_eq!(plan.scope.as_deref(), Some("Cafe\u{301}/"));
    let destination = archive.directory.join("normalized.zip");
    save_plan(&source, &plan, &destination).unwrap();
    assert_eq!(
        independent_contents(&destination),
        vec![("Cafe\u{301}/new.txt".into(), b"new".to_vec())]
    );
    assert_eq!(fs::read(&archive.path).unwrap(), fixture.bytes);
}

#[cfg(unix)]
#[test]
fn a_trailing_slash_or_dot_cannot_follow_a_directory_link() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"original.txt", b"original")], b"");
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let disk = archive.directory.join("input");
    write_file(&disk.join("child.txt"), b"child", None);
    let link = archive.directory.join("link");
    std::os::unix::fs::symlink(&disk, &link).unwrap();
    for stem in [link.clone(), link.join(""), link.join(".")] {
        let preview = plan(
            &source,
            std::slice::from_ref(&stem),
            "",
            UpdateMode::AddReplace,
        );
        assert_eq!(actions(&preview), pairs(&[("link", "skip:Link")]));
        let result = plan_inputs(
            &source,
            no_edits(&BTreeSet::new(), &StagedFiles::new()),
            &InputRequest {
                sources: &[stem],
                destination: "",
                mode: UpdateMode::Synchronize,
                filter: None,
            },
            &InputLimits::default(),
            &CancellationToken::new(),
        );
        assert!(matches!(result, Err(ArchiveError::Unsupported(_))));
    }
    for ordinary in [disk.clone(), disk.join(""), disk.join(".")] {
        let add = plan(
            &source,
            std::slice::from_ref(&ordinary),
            "",
            UpdateMode::AddReplace,
        );
        assert_eq!(
            actions(&add),
            pairs(&[("input/", "add"), ("input/child.txt", "add")])
        );
        let sync = plan(&source, &[ordinary], "", UpdateMode::Synchronize);
        assert_eq!(
            actions(&sync),
            pairs(&[("child.txt", "add"), ("original.txt", "delete")])
        );
    }
    assert_eq!(fs::read(&archive.path).unwrap(), fixture.bytes);
}
