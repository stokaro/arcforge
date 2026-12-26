//! Names that macOS and Linux can hold and Windows cannot, such as
//! `What's new?.txt`: adding, editing, links, drags and views (#988).

#![cfg(unix)]

use std::os::unix::fs::symlink;

use super::add_files::{actions, no_edits, save_plan};
use super::created_links::{create, link_target, plan_of};
use super::*;
use crate::archive::folder_index::{FolderIndex, FolderPlatform, ItemId, Omission};
use crate::archive::rar::RarWriteOptions;
use crate::archive::sevenz::SevenZipWriteOptions;
use crate::archive::tar::TarWriteOptions;
use crate::archive::wim::WimWriteOptions;

const NAMES: [&str; 4] = ["What's new?.txt", "10:30.txt", "end.", "dev\\x2d.mount"];

/// A folder with one file for each name.
fn tree(directory: &Path) -> PathBuf {
    let root = directory.join("tree");
    fs::create_dir(&root).unwrap();
    for name in NAMES {
        fs::write(root.join(name), name).unwrap();
    }
    root
}

fn options(format: CreateFormat) -> CreateOptions {
    CreateOptions {
        format,
        ..CreateOptions::default()
    }
}

fn add(source: &ArchiveSnapshot, sources: &[PathBuf]) -> InputPlan {
    add_into(source, sources, "").unwrap()
}

fn add_into(
    source: &ArchiveSnapshot,
    sources: &[PathBuf],
    destination: &str,
) -> Result<InputPlan, ArchiveError> {
    plan_inputs(
        source,
        no_edits(&BTreeSet::new(), &StagedFiles::new()),
        &InputRequest {
            sources,
            destination,
            mode: UpdateMode::AddReplace,
            filter: None,
        },
        &InputLimits::default(),
        &CancellationToken::new(),
    )
}

/// The paths a plan leaves out because of their names.
fn refused(plan: &InputPlan) -> Vec<&str> {
    let mut paths: Vec<_> = plan
        .items
        .iter()
        .filter(|item| {
            matches!(
                item.action,
                InputAction::Skip {
                    reason: InputSkip::NotPortable { .. }
                }
            )
        })
        .map(|item| item.path.as_str())
        .collect();
    paths.sort_unstable();
    paths
}

fn extract(snapshot: &ArchiveSnapshot, output: &Path) -> Result<ExtractionReport, ArchiveError> {
    extract_archive(
        snapshot,
        &ExtractionSelection::All,
        output,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
}

#[test]
fn files_are_added_to_an_archive_under_their_own_names() {
    let archive = TempArchive::new(&[]);
    let first = archive.directory.join("first.txt");
    fs::write(&first, b"first").unwrap();
    let root = tree(&archive.directory);
    for (name, format) in [
        ("add.zip", CreateFormat::Zip),
        (
            "add.7z",
            CreateFormat::SevenZip(SevenZipWriteOptions::default()),
        ),
    ] {
        let source = create(
            &plan_of(std::slice::from_ref(&first)),
            &archive.directory.join(name),
            &options(format),
        )
        .unwrap()
        .snapshot;
        let plan = add(&source, std::slice::from_ref(&root));
        assert_eq!(plan.summary().problems, 0, "{name}: {:?}", actions(&plan));
        let saved = save_plan(
            &source,
            &plan,
            &archive.directory.join(format!("saved-{name}")),
        )
        .unwrap_or_else(|error| panic!("{name}: {error}"));
        let output = archive.directory.join(format!("out-{name}"));
        extract(&saved.snapshot, &output).unwrap();
        for file in NAMES {
            assert_eq!(
                fs::read(output.join("tree").join(file)).unwrap(),
                file.as_bytes(),
                "{name}"
            );
        }
    }
}

#[test]
fn a_name_that_the_format_cannot_store_is_a_problem_of_the_plan() {
    let archive = TempArchive::new(&[]);
    let root = tree(&archive.directory);
    fs::write(root.join("plain.txt"), b"plain").unwrap();
    let plan = plan_of(std::slice::from_ref(&root));
    let every = [
        "tree/10:30.txt",
        "tree/What's new?.txt",
        "tree/dev\\x2d.mount",
        "tree/end.",
    ];
    let backslash = ["tree/dev\\x2d.mount"];
    for (name, format, expected) in [
        (
            "new.wim",
            CreateFormat::Wim(WimWriteOptions::default()),
            &every[..],
        ),
        ("new.cab", CreateFormat::Cab, &backslash[..]),
        (
            "new.rar",
            CreateFormat::Rar(RarWriteOptions::default()),
            &backslash[..],
        ),
        (
            "new.tar",
            CreateFormat::Tar(TarWriteOptions::default()),
            &[],
        ),
        ("new.zip", CreateFormat::Zip, &[]),
    ] {
        assert_eq!(
            refused(plan.for_format(&format).preview()),
            expected,
            "{name}"
        );
        let output = archive.directory.join(name);
        let mut options = options(format);
        if !expected.is_empty() {
            // Nothing is left out without the user's choice.
            create(&plan, &output, &options).unwrap_err();
            assert!(!output.exists(), "{name}");
            options.skip_problems = true;
        }
        let created =
            create(&plan, &output, &options).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(created.report.files, 5 - expected.len(), "{name}");

        // The same names, added to that archive afterwards.
        if created
            .snapshot
            .capabilities()
            .supports(ArchiveCapability::AddFiles)
        {
            let other = archive.directory.join(format!("other-{name}"));
            fs::create_dir(&other).unwrap();
            for file in NAMES {
                fs::write(other.join(file), b"more").unwrap();
            }
            let added = add(&created.snapshot, std::slice::from_ref(&other));
            assert_eq!(refused(&added).len(), expected.len(), "{name}");
            save_plan(
                &created.snapshot,
                &added,
                &archive.directory.join(format!("saved-{name}")),
            )
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        }
    }
}

#[test]
fn links_to_such_names_are_stored_and_created() {
    let archive = TempArchive::new(&[]);
    let root = tree(&archive.directory);
    for (index, name) in NAMES.into_iter().enumerate() {
        symlink(name, root.join(format!("link{index}"))).unwrap();
    }
    for (name, format) in [
        ("links.zip", CreateFormat::Zip),
        ("links.tar", CreateFormat::Tar(TarWriteOptions::default())),
    ] {
        let created = create(
            &plan_of(std::slice::from_ref(&root)),
            &archive.directory.join(name),
            &options(format),
        )
        .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(created.report.links, 4, "{name}");
        let output = archive.directory.join(format!("out-{name}"));
        let report = extract(&created.snapshot, &output).unwrap();
        assert_eq!(report.links_created, 4, "{name}: {:?}", report.skipped);
        for (index, target) in NAMES.into_iter().enumerate() {
            let link = format!("tree/link{index}");
            assert_eq!(
                link_target(&created.snapshot, &link).as_deref(),
                Some(target)
            );
            assert_eq!(fs::read_link(output.join(link)).unwrap(), Path::new(target));
        }
    }
}

/// `fixture` with every entry made by `system` in "version made by".
fn made_by(entries: &[EntryFixture], system: u8) -> Vec<u8> {
    let mut fixture = zip_fixture(entries, b"");
    for header in fixture.central_headers {
        fixture.bytes[header + 5] = system;
    }
    fixture.bytes
}

/// Only Unix (3) and Darwin (19) are known to have the backslash as a part
/// of the name. The permissions do not matter: this fixture has none.
#[test]
fn the_system_that_made_a_zip_entry_decides_what_a_backslash_is() {
    let entries = [
        EntryFixture::stored(b"folder\\", b""),
        EntryFixture::stored(b"folder\\file", b"data"),
    ];
    for (system, part_of_the_name) in [(0, false), (3, true), (10, false), (11, false), (19, true)]
    {
        let file = TempArchive::new(&made_by(&entries, system));
        let snapshot = file.open();
        assert_eq!(snapshot.entries[1].posix_permissions, None);
        assert_eq!(snapshot.entries[0].is_directory, !part_of_the_name);
        let output = file.directory.join("out");
        extract(&snapshot, &output).unwrap();
        let written = if part_of_the_name {
            "folder\\file"
        } else {
            "folder/file"
        };
        assert_eq!(fs::read(output.join(written)).unwrap(), b"data", "{system}");
        assert_eq!(output.join("folder").is_dir(), !part_of_the_name);
        for platform in [FolderPlatform::MacOs, FolderPlatform::Linux] {
            let tree = index(&snapshot, platform);
            assert_eq!(
                tree.lookup(ItemId::ROOT, "folder\\file").is_some(),
                part_of_the_name,
                "{system}"
            );
        }
    }
}

/// install4j writes each folder of its macOS media with both separators.
/// Together they are one, and do not make a part of the path without a name.
#[test]
fn a_folder_that_ends_with_both_separators_has_one() {
    let entries = [
        EntryFixture::stored(b"bin\\/", b""),
        EntryFixture::stored(b"bin/tool", b"data"),
        EntryFixture::stored(b"lib\\/deep\\/", b""),
    ];
    let file = TempArchive::new(&made_by(&entries, 0));
    let snapshot = file.open();
    let names: Vec<_> = snapshot
        .entries
        .iter()
        .map(|entry| (entry.name.display.as_str(), entry.is_directory))
        .collect();
    assert_eq!(
        names,
        [("bin/", true), ("bin/tool", false), ("lib/deep/", true)]
    );
    let output = file.directory.join("out");
    extract(&snapshot, &output).unwrap();
    assert_eq!(fs::read(output.join("bin/tool")).unwrap(), b"data");
    assert!(output.join("lib/deep").is_dir());
}

/// 0x5c is also the second byte of `表` in Shift JIS.
#[test]
fn a_backslash_byte_inside_a_character_is_no_separator() {
    let name = b"\x95\x5c\\\x95\x5c";
    let file = TempArchive::new(&made_by(&[EntryFixture::stored(name, b"")], 0));
    let snapshot = file.open_with(FilenameEncoding::ShiftJis);
    assert_eq!(snapshot.entries[0].name.display, "表/表");
    assert!(!snapshot.entries[0].is_directory);
}

/// The folders of a ZIP from an older Windows, in the code page of the
/// system, with a backslash at the end and nothing else that marks them.
#[test]
fn a_folder_in_an_old_code_page_is_a_folder() {
    use FilenameEncoding as E;
    for (encoding, folder, name) in [
        (E::Cp866, &b"\xaf\xa0\xaf\xaa\xa0"[..], "папка"),
        (E::ShiftJis, b"\x95\x5c", "表"),
        (E::Cp437, b"caf\x82", "café"),
    ] {
        let entries = [
            EntryFixture::stored(&[folder, b"\\"].concat(), b""),
            EntryFixture::stored(&[folder, b"\\a.txt"].concat(), b"data"),
        ];
        let file = TempArchive::new(&made_by(&entries, 0));
        let check = |snapshot: &ArchiveSnapshot, output: &str| {
            assert_eq!(snapshot.entries[0].name.display, format!("{name}/"));
            assert_eq!(snapshot.entries[0].kind, EntryKind::Directory);
            let output = file.directory.join(output);
            extract(snapshot, &output).unwrap();
            assert_eq!(fs::read(output.join(name).join("a.txt")).unwrap(), b"data");
        };
        check(&file.open_with(encoding), "out");
        let fixture = zip_fixture(&entries, b"");
        fs::write(&file.path, &fixture.bytes[..fixture.central_offset + 10]).unwrap();
        let recovered = scan_entries(
            &file.path,
            &in_encoding(encoding),
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap();
        check(&recovered, "recovered");
    }
}

fn in_encoding(encoding: FilenameEncoding) -> FilenamePolicy {
    FilenamePolicy {
        archive: FilenameChoice {
            encoding: Some(encoding),
            ..FilenameChoice::default()
        },
        ..FilenamePolicy::default()
    }
}

impl TempArchive {
    fn open_with(&self, encoding: FilenameEncoding) -> ArchiveSnapshot {
        let cancel = CancellationToken::new();
        let policy = in_encoding(encoding);
        open_archive(&self.path, &policy, &ArchiveLimits::default(), &cancel).unwrap()
    }
}

#[test]
fn a_separator_of_windows_never_leads_out_of_the_destination() {
    for name in [
        &b"..\\up.txt"[..],
        b"C:\\up.txt",
        b"\\\\server\\up.txt",
        b"a\\\\up.txt",
    ] {
        let file = TempArchive::new(&made_by(&[EntryFixture::stored(name, b"data")], 0));
        let output = file.directory.join("out");
        let report = extract(&file.open(), &output).unwrap();
        let left_out = u64::from(name.starts_with(b".."));
        assert_eq!(report.left_out(), left_out, "{report:?}");
        assert_eq!(report.relative_paths, 1 - left_out, "{report:?}");
        assert_eq!(fs::read_dir(&file.directory).unwrap().count(), 2);
    }
}

#[test]
fn a_backslash_found_by_a_scan_or_in_a_zip64_separates_folders() {
    let entries = [EntryFixture::stored(b"folder\\file", b"data")];
    // Cut off in the central directory: only the local headers are left.
    let fixture = zip_fixture(&entries, b"");
    let file = TempArchive::new(&fixture.bytes[..fixture.central_offset + 10]);
    let recovered = scan_entries(
        &file.path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let output = file.directory.join("out");
    extract(&recovered, &output).unwrap();
    assert_eq!(fs::read(output.join("folder/file")).unwrap(), b"data");

    // A ZIP64 extra field with both sizes makes the format `zip64`.
    let mut bytes = Vec::new();
    let mut large = EntryFixture::stored(b"folder\\file", b"data");
    push16(&mut large.extra, 1);
    push16(&mut large.extra, 16);
    push64(&mut large.extra, 4);
    push64(&mut large.extra, 4);
    let fixture = zip_fixture(&[large], b"");
    bytes.extend_from_slice(&fixture.bytes);
    let central = fixture.central_headers[0];
    bytes[central + 5] = 0;
    for sizes in [18, central + 20] {
        bytes[sizes..sizes + 8].fill(0xff);
    }
    let file = TempArchive::new(&bytes);
    let snapshot = file.open();
    assert_eq!(snapshot.capabilities().format.id, "zip64");
    let output = file.directory.join("out");
    extract(&snapshot, &output).unwrap();
    assert_eq!(fs::read(output.join("folder/file")).unwrap(), b"data");
}

fn index(snapshot: &ArchiveSnapshot, platform: FolderPlatform) -> FolderIndex {
    FolderIndex::build(
        snapshot,
        platform,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap()
}

#[test]
fn an_archive_folder_shows_what_extraction_writes() {
    let entries = NAMES.map(|name| EntryFixture::stored(name.as_bytes(), b"data"));
    let file = TempArchive::new(&zip_fixture(&entries, b"").bytes);
    let snapshot = file.open();
    for platform in [FolderPlatform::MacOs, FolderPlatform::Linux] {
        let tree = index(&snapshot, platform);
        for name in NAMES {
            assert!(tree.lookup(ItemId::ROOT, name).is_some(), "{name}");
        }
        assert!(tree.omissions().is_empty());
    }
    let windows = index(&snapshot, FolderPlatform::Windows);
    for name in ["What's new_.txt", "10_30.txt", "end_", "dev_x2d.mount"] {
        assert!(windows.lookup(ItemId::ROOT, name).is_some(), "{name}");
    }
    assert!(windows.omissions().is_empty());
}

/// A name from Unix that would start at the root of a disk or a server.
#[test]
fn an_archive_folder_on_windows_leaves_out_a_name_that_starts_with_a_backslash() {
    let entries = [EntryFixture::stored(b"\\\\server\\share", b"data")];
    let file = TempArchive::new(&zip_fixture(&entries, b"").bytes);
    let windows = index(&file.open(), FolderPlatform::Windows);
    assert_eq!(windows.omissions(), [(0, Omission::UnsafePath)]);
}

#[test]
fn a_promised_file_with_such_a_name_is_written() {
    let entries =
        NAMES.map(|name| EntryFixture::stored(format!("Docs/{name}").as_bytes(), b"data"));
    let file = TempArchive::new(&zip_fixture(&entries, b"").bytes);
    let snapshot = file.open();
    for (id, name) in NAMES.into_iter().enumerate() {
        let destination = file.directory.join(name);
        let report = extract_promised(
            &snapshot,
            PromisedExtraction {
                archive_path: &format!("Docs/{name}"),
                directory: false,
                entries: &[id as EntryId],
                destination: &destination,
            },
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(report.status, ExtractionStatus::Completed);
        assert_eq!(fs::read(&destination).unwrap(), b"data");
    }
    let all: Vec<EntryId> = (0..NAMES.len() as EntryId).collect();
    let folder = file.directory.join("Docs");
    extract_promised(
        &snapshot,
        PromisedExtraction {
            archive_path: "Docs",
            directory: true,
            entries: &all,
            destination: &folder,
        },
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(fs::read_dir(&folder).unwrap().count(), NAMES.len());
}

/// A typed name must fit every system. The names that are there already
/// stay as they are when their folder or they themselves move.
#[test]
fn entries_with_such_names_are_moved_copied_and_kept_in_a_renamed_folder() {
    let entries = [
        EntryFixture::stored(b"What?/", b""),
        EntryFixture::stored(b"What?/10:30.txt", b"data"),
        EntryFixture::stored(b"Other/", b""),
    ];
    let file = TempArchive::new(&zip_fixture(&entries, b"").bytes);
    let source = Arc::new(file.open());
    let removed = BTreeSet::new();
    let files = StagedFiles::new();
    let cancel = CancellationToken::new();
    let edits = || no_edits(&removed, &files);
    let entry = [RenameTarget::Entry(1)];

    let moved = plan_move(&source, edits(), &entry, "Other", &cancel).unwrap();
    assert_eq!(&*moved.renamed[&1], "Other/10:30.txt");

    let renamed = plan_rename_with_edits(
        &source,
        edits(),
        RenameTarget::Folder("What?"),
        "New",
        &cancel,
    )
    .unwrap();
    assert_eq!(&*renamed.renamed[&1], "New/10:30.txt");
    for typed in ["a?b", "end.", "nul.txt", "x\\y"] {
        for target in [RenameTarget::Folder("What?"), RenameTarget::Entry(1)] {
            plan_rename_with_edits(&source, edits(), target, typed, &cancel).unwrap_err();
        }
        plan_new_folder(&source, edits(), "What?", typed, &cancel).unwrap_err();
    }

    // A file goes into the folder that is there; a new one is typed.
    let disk = file.directory.join("added.txt");
    fs::write(&disk, b"added").unwrap();
    let plan = add_into(&source, std::slice::from_ref(&disk), "What?").unwrap();
    assert_eq!(
        actions(&plan),
        [("What?/added.txt".to_owned(), "add".to_owned())]
    );
    add_into(&source, std::slice::from_ref(&disk), "What?/Why?").unwrap_err();
    add_into(&source, std::slice::from_ref(&disk), "New?").unwrap_err();

    let folder = plan_new_folder(&source, edits(), "What?", "Sub", &cancel).unwrap();
    assert_eq!(&*folder, "What?/Sub/");

    let copied = plan_copy(&source, edits(), &entry, "Other", &cancel).unwrap();
    let destination = file.directory.join("copied.zip");
    let mut staged = files.clone();
    staged.copied.extend(copied.copied.clone());
    staged.added.extend(copied.added.clone());
    let saved = save_archive(
        &source,
        ArchiveEdits {
            new_folders: &NewFolders::from([folder]),
            ..no_edits(&removed, &staged)
        },
        SaveTarget::NewFile(&destination),
        &StreamLimits::default(),
        &cancel,
    )
    .unwrap();
    let output = file.directory.join("out");
    extract(&saved.snapshot, &output).unwrap();
    assert_eq!(fs::read(output.join("Other/10:30.txt")).unwrap(), b"data");
    assert!(output.join("What?/Sub").is_dir());
}

#[test]
fn cleanup_removes_the_metadata_of_a_folder_icon() {
    // `Icon\r` holds the custom icon of a Mac folder.
    let mut metadata = vec![0; 26];
    metadata[..8].copy_from_slice(b"\0\x05\x16\x07\0\x02\0\0");
    metadata[24..26].copy_from_slice(&1_u16.to_be_bytes());
    for number in [2_u32, 38, 4] {
        metadata.extend_from_slice(&number.to_be_bytes());
    }
    metadata.extend_from_slice(b"fork");
    let entries = [
        EntryFixture::stored(b"F/Icon\r", b""),
        EntryFixture::stored(b"__MACOSX/F/._Icon\r", &metadata),
    ];
    let file = TempArchive::new(&zip_fixture(&entries, b"").bytes);
    let plan = plan_portable_cleanup(
        &file.open(),
        no_edits(&BTreeSet::new(), &StagedFiles::new()),
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(plan.removals.len(), 1, "{plan:?}");
}

/// #991: the path is quoted once, and the message is not escaped again.
#[test]
fn an_error_shows_a_backslash_in_a_path_as_other_paths_do() {
    let error = ArchiveError::InputUnavailable {
        path: "a\\b\n\u{202e}".into(),
        reason: "is missing".into(),
    };
    assert_eq!(
        escape_message(&error.to_string()),
        r#""a\\b\n\u{202e}" is missing; nothing was saved"#
    );
}
