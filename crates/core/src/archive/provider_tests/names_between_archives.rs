//! Names that the disk cannot hold, on their way out of an archive and into
//! another one (#1059).

use super::add_files::{actions, no_edits, save_plan};
use super::*;
use crate::archive::extraction::test_rules;
use crate::archive::temporary::{Outgoing, Sensitivity, Session, Ticket, clipboard_key, import};

const NAMES: [&str; 6] = [
    "What?/when?.txt",
    "What?/a?.txt",
    "What?/A?.txt",
    "What?/a_.txt",
    "What?/twice.txt",
    "What?/twice.txt",
];

fn source() -> (TempArchive, ArchiveSnapshot) {
    let entries = NAMES
        .iter()
        .enumerate()
        .map(|(id, name)| EntryFixture::stored(name.as_bytes(), format!("data {id}").as_bytes()))
        .collect::<Vec<_>>();
    let file = TempArchive::new(&zip_fixture(&entries, b"").bytes);
    let snapshot = file.open();
    (file, snapshot)
}

fn extract_for_transfer(snapshot: &ArchiveSnapshot, folder: &Path) -> ExtractionReport {
    let _windows = test_rules::windows();
    let report = extract_archive(
        snapshot,
        &ExtractionSelection::All,
        folder,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
    report
}

/// The files go over the disk, which holds them under other names. The
/// target gets the names of the source archive, but for two that it would
/// take for one, and those with a number.
#[test]
fn items_copied_to_another_archive_keep_their_names() {
    let (file, snapshot) = source();
    let root = fs::canonicalize(&file.directory).unwrap().join("recovery");
    let session = Session::start(&root).unwrap();
    let key = clipboard_key("What?");
    let outgoing =
        Outgoing::create(&session, key.clone(), true, "a.zip", Sensitivity::Ordinary).unwrap();
    let report = extract_for_transfer(&snapshot, &outgoing.items_path());
    let items = ["What_".to_owned()];
    let paths = outgoing.publish(&items, &report.changed_names).unwrap();
    assert_eq!(paths, [outgoing.items_path().join("What_")]);

    let cancel = CancellationToken::new();
    let target = Session::start(&root).unwrap();
    let ticket = Ticket::find_by_key(&target, &key).unwrap();
    let ready = ticket.wait_ready(&cancel).unwrap();
    let imported = import(&target, &ready, &cancel).unwrap().unwrap();

    let other =
        TempArchive::new(&zip_fixture(&[EntryFixture::stored(b"there.txt", b"there")], b"").bytes);
    let into = other.open();
    let plan = plan_named_inputs(
        &into,
        no_edits(&BTreeSet::new(), &StagedFiles::new()),
        &InputRequest {
            sources: &imported.sources,
            destination: "",
            mode: UpdateMode::AddReplace,
            filter: None,
        },
        &imported.names,
        &InputLimits::default(),
        &cancel,
    )
    .unwrap();
    assert_eq!(plan.summary().problems, 0, "{:?}", actions(&plan));
    let saved = save_plan(&into, &plan, &other.directory.join("saved.zip")).unwrap();
    let mut stored: Vec<(String, Vec<u8>)> = saved
        .snapshot
        .entries
        .iter()
        .filter(|entry| !entry.is_directory)
        .map(|entry| {
            let limits = ArchiveLimits::default();
            let preview = preview_entry(&saved.snapshot, entry.id, &limits, &cancel).unwrap();
            (entry.name.display.clone(), preview.bytes)
        })
        .collect();
    stored.sort();
    // `a?` and `A?` are one name for an archive that Windows has to extract.
    let wanted = [
        ("What?/a_ (1).txt", 1),
        ("What?/A_ (2).txt", 2),
        ("What?/a_.txt", 3),
        ("What?/twice (1).txt", 5),
        ("What?/twice.txt", 4),
        ("What?/when?.txt", 0),
        ("there.txt", 9),
    ];
    let mut wanted = wanted.map(|(name, id)| match id {
        9 => (name.to_owned(), b"there".to_vec()),
        id => (name.to_owned(), format!("data {id}").into_bytes()),
    });
    wanted.sort();
    assert_eq!(stored, wanted);

    // The source of a cut finds each entry by the name it had on the disk.
    let names = WrittenNames::new(&report.changed_names);
    let written: BTreeSet<String> = snapshot
        .entries
        .iter()
        .map(|entry| names.of(Some(entry.id), &entry.name.display, false))
        .collect();
    let files = plan.items.iter().filter(|item| !item.directory);
    let files = files.filter_map(|item| Some((item.source.as_deref()?, false)));
    let moved = imported.tickets[0].saved(files);
    assert_eq!(moved, written);
}

/// The receiver of a drag chooses the name of the item. What is in a folder
/// gets names that the disk can hold.
#[test]
fn a_dragged_item_with_a_new_name_is_written() {
    let (file, snapshot) = source();
    let _windows = test_rules::windows();
    let promise = |archive_path: &str, directory, entries: &[EntryId], name: &str| {
        let destination = file.directory.join(name);
        let report = extract_promised(
            &snapshot,
            PromisedExtraction {
                archive_path,
                directory,
                entries,
                destination: &destination,
            },
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
        destination
    };
    let one = promise(NAMES[1], false, &[1], "a_.txt");
    assert_eq!(fs::read(one).unwrap(), b"data 1");
    let all: Vec<EntryId> = (0..NAMES.len() as EntryId).collect();
    let folder = promise("What?", true, &all, "What_");
    for (name, id) in [
        ("when_.txt", 0),
        ("a_ (1).txt", 1),
        ("A_ (2).txt", 2),
        ("a_.txt", 3),
        ("twice.txt", 4),
        ("twice (1).txt", 5),
    ] {
        let data = format!("data {id}").into_bytes();
        assert_eq!(fs::read(folder.join(name)).unwrap(), data, "{name}");
    }
    assert_eq!(fs::read_dir(&folder).unwrap().count(), NAMES.len());
}

/// A name that no disk here can hold does not keep its entry from being
/// moved or copied in the archive.
#[test]
fn an_entry_with_a_name_that_no_disk_holds_is_moved_and_copied() {
    let long = format!("Docs/{}.txt", "n".repeat(300));
    let entries = [
        EntryFixture::stored(long.as_bytes(), b"long"),
        EntryFixture::stored(b"Other/", b""),
    ];
    let file = TempArchive::new(&zip_fixture(&entries, b"").bytes);
    let source = Arc::new(file.open());
    let (removed, files) = (BTreeSet::new(), StagedFiles::new());
    let cancel = CancellationToken::new();
    let entry = [RenameTarget::Entry(0)];
    let moved = plan_move(
        &source,
        no_edits(&removed, &files),
        &entry,
        "Other",
        &cancel,
    )
    .unwrap();
    let wanted = long.replace("Docs/", "Other/");
    assert_eq!(*moved.renamed[&0], wanted);

    let copied = plan_copy(
        &source,
        no_edits(&removed, &files),
        &entry,
        "Other",
        &cancel,
    )
    .unwrap();
    let mut staged = StagedFiles::new();
    staged.copied.extend(copied.copied.clone());
    let saved = save_archive(
        &source,
        no_edits(&removed, &staged),
        SaveTarget::NewFile(&file.directory.join("copied.zip")),
        &StreamLimits::default(),
        &cancel,
    )
    .unwrap();
    let names: BTreeSet<&str> = saved
        .snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.as_str())
        .collect();
    assert_eq!(names, [&*long, &*wanted, "Other/"].into());
}
