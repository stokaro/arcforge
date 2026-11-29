//! Copies of entries inside one archive (#160).

use std::collections::BTreeMap;
use std::io::Read;

use super::add_files::{independent_contents, names, no_edits, write_file};
use super::*;

fn copy_plan(
    source: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    targets: &[RenameTarget<'_>],
    destination: &str,
) -> Result<CopyPlan, ArchiveError> {
    plan_copy(
        source,
        edits,
        targets,
        destination,
        &CancellationToken::new(),
    )
}

fn merged(files: &StagedFiles, plan: &CopyPlan) -> StagedFiles {
    let mut files = files.clone();
    files.copied.extend(plan.copied.clone());
    files.added.extend(plan.added.clone());
    files
}

fn save(source: &ArchiveSnapshot, edits: ArchiveEdits<'_>, destination: &Path) -> SavedArchive {
    save_archive(
        source,
        edits,
        SaveTarget::NewFile(destination),
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap()
}

/// The raw compressed bytes of every entry, read by an independent reader.
fn raw_data(path: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut archive = zip::ZipArchive::new(File::open(path).unwrap()).unwrap();
    (0..archive.len())
        .map(|index| {
            let mut file = archive.by_index_raw(index).unwrap();
            let mut data = Vec::new();
            file.read_to_end(&mut data).unwrap();
            (file.name().unwrap().into_owned(), data)
        })
        .collect()
}

#[test]
fn a_copy_in_the_same_folder_takes_the_platform_copy_name_and_the_same_data() {
    let mut described = EntryFixture::deflated(b"docs/report.txt", &[b'r'; 4096]);
    described.descriptor = Some(true);
    let fixture = zip_fixture(&[EntryFixture::stored(b"docs/", b""), described], b"");
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let removed = BTreeSet::new();
    let files = StagedFiles::new();
    let first = copy_plan(
        &source,
        no_edits(&removed, &files),
        &[RenameTarget::Entry(1)],
        "docs",
    )
    .unwrap();
    let first_name = format!("docs/{}", copy_name("report.txt", 1, false));
    assert_eq!(first.top, [Arc::<str>::from(first_name.as_str())]);
    let files = merged(&files, &first);
    let second = copy_plan(
        &source,
        no_edits(&removed, &files),
        &[RenameTarget::Entry(1)],
        "docs",
    )
    .unwrap();
    let second_name = format!("docs/{}", copy_name("report.txt", 2, false));
    assert_eq!(second.top, [Arc::<str>::from(second_name.as_str())]);
    // A copy of a copy is a copy of the same entry.
    let third = copy_plan(
        &source,
        no_edits(&removed, &files),
        &[RenameTarget::Staged(&first_name)],
        "",
    )
    .unwrap();
    assert_eq!(third.copied.values().copied().collect::<Vec<_>>(), [1]);
    let files = merged(&merged(&files, &second), &third);

    let destination = archive.directory.join("copied.zip");
    let saved = save(&source, no_edits(&removed, &files), &destination);
    assert_eq!(saved.report.entries_copied, 3);
    assert_eq!(saved.report.entries_retained, 2);
    let raw = raw_data(&destination);
    let original = &raw["docs/report.txt"];
    let third_name = copy_name("report.txt", 1, false);
    for name in [&first_name, &second_name, &third_name] {
        assert_eq!(&raw[name.as_str()], original, "{name}");
    }
    let contents = independent_contents(&destination);
    assert!(
        contents
            .iter()
            .filter(|(_, data)| data == &vec![b'r'; 4096])
            .count()
            == 4
    );
    assert_eq!(fs::read(&archive.path).unwrap(), fixture.bytes);
}

#[test]
fn a_folder_is_copied_with_its_records_children_new_folders_and_added_files() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"docs/", b""),
            EntryFixture::stored(b"docs/a.txt", b"a"),
            EntryFixture::stored(b"other/", b""),
        ],
        b"",
    );
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let disk = archive.directory.join("disk");
    write_file(&disk.join("b.txt"), b"from disk", None);
    let mut files = StagedFiles::new();
    files.added.insert(
        Arc::from("docs/b.txt"),
        StagedInput::new(
            disk.join("b.txt"),
            &fs::metadata(disk.join("b.txt")).unwrap(),
        ),
    );
    let new_folders = NewFolders::from([Arc::<str>::from("docs/sub/")]);
    let removed = BTreeSet::new();
    let edits = ArchiveEdits {
        new_folders: &new_folders,
        ..no_edits(&removed, &files)
    };

    // Into another folder the name is free and stays.
    let plan = copy_plan(&source, edits, &[RenameTarget::Folder("docs/")], "other").unwrap();
    assert_eq!(plan.top, [Arc::<str>::from("other/docs/")]);
    assert_eq!(
        plan.copied.keys().map(|path| &**path).collect::<Vec<_>>(),
        ["other/docs/", "other/docs/a.txt"]
    );
    assert_eq!(
        plan.added.keys().map(|path| &**path).collect::<Vec<_>>(),
        ["other/docs/b.txt"]
    );
    assert_eq!(
        plan.new_folders
            .iter()
            .map(|path| &**path)
            .collect::<Vec<_>>(),
        ["other/docs/sub/"]
    );
    // Into itself it cannot go.
    let inside = copy_plan(&source, edits, &[RenameTarget::Folder("docs")], "docs/sub");
    assert!(
        matches!(&inside, Err(ArchiveError::Unsupported(message)) if message.contains("into itself")),
        "{inside:?}"
    );

    let files = merged(&files, &plan);
    let mut all_folders = new_folders.clone();
    all_folders.extend(plan.new_folders.iter().cloned());
    let destination = archive.directory.join("folder.zip");
    let saved = save(
        &source,
        ArchiveEdits {
            new_folders: &all_folders,
            ..no_edits(&removed, &files)
        },
        &destination,
    );
    assert_eq!(
        names(&saved.snapshot),
        [
            "docs/",
            "docs/a.txt",
            "other/",
            "docs/sub/",
            "other/docs/sub/",
            "docs/b.txt",
            "other/docs/b.txt",
            "other/docs/",
            "other/docs/a.txt",
        ]
    );
    let contents = independent_contents(&destination);
    assert!(contents.contains(&("other/docs/b.txt".to_owned(), b"from disk".to_vec())));
    assert!(contents.contains(&("other/docs/a.txt".to_owned(), b"a".to_vec())));
}

#[test]
fn a_copy_survives_deleting_its_source_and_encrypted_entries_are_refused() {
    let mut locked = EntryFixture::stored(b"locked.bin", b"secret");
    locked.flags = 1;
    let fixture = zip_fixture(&[EntryFixture::stored(b"a.txt", b"a"), locked], b"");
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let files = StagedFiles::new();
    let none = BTreeSet::new();
    let refused = copy_plan(
        &source,
        no_edits(&none, &files),
        &[RenameTarget::Entry(1)],
        "",
    );
    assert!(
        matches!(&refused, Err(ArchiveError::Unsupported(message)) if message.contains("encrypted")),
        "{refused:?}"
    );
    let plan = copy_plan(
        &source,
        no_edits(&none, &files),
        &[RenameTarget::Entry(0)],
        "",
    )
    .unwrap();
    let files = merged(&files, &plan);
    let removed = BTreeSet::from([0, 1]);
    let destination = archive.directory.join("deleted.zip");
    let saved = save(&source, no_edits(&removed, &files), &destination);
    let copy = copy_name("a.txt", 1, false);
    assert_eq!(names(&saved.snapshot), [copy.as_str()]);
    assert_eq!(independent_contents(&destination), [(copy, b"a".to_vec())]);
}
