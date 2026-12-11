//! The same AppleDouble members in ZIP, ZIP64, 7z, RAR and TAR (#553):
//! names that propose a member, bytes that decide, and one extraction
//! policy for all of them.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::*;
use crate::archive::apple_double::build;
use crate::archive::rar::RarWriteOptions;
use crate::archive::sevenz::SevenZipWriteOptions;
use crate::archive::tar::TarWriteOptions;
use crate::archive::{
    AppleDoubleAction, AppleDoubleChoice, AppleDoubleResult, AppleDoubleSkip, AppleDoubleSummary,
    ArchiveLimits, ArchivePassword, AttributeSize, CreateFormat, CreateOptions, ExtractionLimits,
    ExtractionOptions, ExtractionReport, ExtractionSelection, FilenamePolicy, InputLimits,
    NewArchiveEncryption, SkipReason, create_archive_encrypted, extract_archive_with, open_archive,
    plan_new_archive_inputs, preview_extraction,
};

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "arcforge-appledouble-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        path
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn unhex(text: &str) -> Vec<u8> {
    let digits: Vec<u8> = text.bytes().filter(u8::is_ascii_hexdigit).collect();
    digits
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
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

fn names(root: &Path) -> Vec<String> {
    tree(root).into_iter().map(|(name, _)| name).collect()
}

fn finder(text: &[u8]) -> [u8; 32] {
    let mut info = [0; 32];
    info[..text.len()].copy_from_slice(text);
    info
}

fn file_member() -> Vec<u8> {
    build(finder(b"TEXTttxt"), &[("com.example.a", b"first")], b"fork")
}

fn folder_member() -> Vec<u8> {
    build([0; 32], &[("com.example.folder", b"folder attr")], b"")
}

fn orphan_member() -> Vec<u8> {
    build([0; 32], &[("com.example.x", b"x")], b"")
}

/// The items every format is made from. `sequestered` puts the members
/// under `__MACOSX`, as Finder's Compress does; otherwise each is beside
/// its item. Both have a member with nothing to describe and a `._` file
/// that is not AppleDouble.
fn write_items(folder: &Folder, sequestered: bool) -> Vec<PathBuf> {
    let base = folder.path("items");
    let at = |path: &str| -> String {
        if sequestered {
            format!("items/__MACOSX/{path}")
        } else {
            format!("items/{path}")
        }
    };
    folder.write("items/Notes/a.txt", b"alpha");
    folder.write("items/Notes/Sub/b.txt", b"bravo");
    folder.write("items/Notes/plain", b"plain");
    folder.write(&at("Notes/._a.txt"), &file_member());
    folder.write(&at("._Notes"), &folder_member());
    folder.write(&at("Notes/._lonely"), &orphan_member());
    folder.write(&at("Notes/._plain"), b"just a file");
    let mut sources = vec![base.join("Notes")];
    if sequestered {
        sources.push(base.join("__MACOSX"));
    } else {
        sources.push(base.join("._Notes"));
    }
    sources
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    Zip,
    SevenZip,
    Rar { solid: bool },
    Tar,
    TarGz,
}

const KINDS: [Kind; 6] = [
    Kind::Zip,
    Kind::SevenZip,
    Kind::Rar { solid: false },
    Kind::Rar { solid: true },
    Kind::Tar,
    Kind::TarGz,
];

impl Kind {
    fn options(self) -> CreateOptions {
        let format = match self {
            Self::Zip => CreateFormat::Zip,
            Self::SevenZip => CreateFormat::SevenZip(SevenZipWriteOptions::default()),
            Self::Rar { solid } => CreateFormat::Rar(RarWriteOptions {
                solid,
                ..RarWriteOptions::default()
            }),
            Self::Tar => CreateFormat::Tar(TarWriteOptions {
                compression: None,
                ..TarWriteOptions::default()
            }),
            Self::TarGz => CreateFormat::Tar(TarWriteOptions::default()),
        };
        CreateOptions {
            format,
            ..CreateOptions::default()
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Zip => "items.zip",
            Self::SevenZip => "items.7z",
            Self::Rar { solid: false } => "items.rar",
            Self::Rar { solid: true } => "solid.rar",
            Self::Tar => "items.tar",
            Self::TarGz => "items.tar.gz",
        }
    }
}

/// Create a `kind` archive of `sources` in `folder` and open it afresh, so
/// nothing is known about its members yet.
fn create(
    folder: &Folder,
    kind: Kind,
    sources: &[PathBuf],
    password: Option<&str>,
) -> (PathBuf, ArchiveSnapshot) {
    let cancel = CancellationToken::new();
    let inputs = plan_new_archive_inputs(sources, &InputLimits::default(), &cancel).unwrap();
    let destination = folder.path(kind.name());
    let encryption = password.map(|password| NewArchiveEncryption {
        password: ArchivePassword::new(password.into()).unwrap(),
        encrypt_names: false,
    });
    create_archive_encrypted(
        &inputs,
        &destination,
        &kind.options(),
        encryption.as_ref(),
        &StreamLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap_or_else(|error| panic!("{kind:?}: {error}"));
    let snapshot = open(&destination);
    (destination, snapshot)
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

fn id(snapshot: &ArchiveSnapshot, name: &str) -> EntryId {
    snapshot
        .entries
        .iter()
        .find(|entry| entry.name.display.trim_end_matches('/') == name)
        .unwrap_or_else(|| panic!("{name} is listed"))
        .id
}

fn member(snapshot: &ArchiveSnapshot, name: &str) -> AppleDoubleMember {
    snapshot
        .apple_double_member(id(snapshot, name))
        .unwrap_or_else(|| panic!("{name} is named like a member"))
}

fn check_all(snapshot: &ArchiveSnapshot) -> Result<(), ArchiveError> {
    let ids: Vec<EntryId> = snapshot.entries.iter().map(|entry| entry.id).collect();
    check_apple_double(
        snapshot,
        ids,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &WorkProgressSink::default(),
    )
}

fn extract(
    snapshot: &ArchiveSnapshot,
    selection: ExtractionSelection,
    output: &Path,
    options: &ExtractionOptions,
) -> Result<ExtractionReport, ArchiveError> {
    extract_archive_with(
        snapshot,
        &selection,
        output,
        options,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
}

fn choosing(apple_double: AppleDoubleChoice) -> ExtractionOptions {
    ExtractionOptions {
        apple_double,
        ..ExtractionOptions::default()
    }
}

fn outcome<'a>(report: &'a ExtractionReport, path: &str) -> &'a AppleDoubleResult {
    &report
        .apple_double
        .iter()
        .find(|outcome| outcome.path == path)
        .unwrap_or_else(|| panic!("{path} is reported: {:?}", report.apple_double))
        .result
}

#[cfg(target_os = "macos")]
fn attribute(path: &Path, name: &str) -> Option<Vec<u8>> {
    let mut value = vec![0; 4096];
    let length = rustix::fs::getxattr(path, name, &mut value[..]).ok()?;
    value.truncate(length);
    Some(value)
}

#[test]
fn names_propose_what_a_member_describes() {
    use AppleDoubleLayout::{Beside, Sequestered};
    let cases = [
        ("._a", Some((Beside, "a"))),
        ("Notes/._a.txt", Some((Beside, "Notes/a.txt"))),
        ("._.", Some((Beside, ""))),
        ("Notes/._.", Some((Beside, "Notes"))),
        ("__MACOSX/Notes/._a.txt", Some((Sequestered, "Notes/a.txt"))),
        ("__MACOSX/._Notes", Some((Sequestered, "Notes"))),
        ("__MACOSX/._.", Some((Sequestered, ""))),
        // A folder named __MACOSX deeper down is an ordinary folder.
        ("Docs/__MACOSX/._a", Some((Beside, "Docs/__MACOSX/a"))),
        ("._", None),
        ("Notes/a.txt", None),
        ("__MACOSX/Notes/a.txt", None),
        ("Notes/_.a", None),
    ];
    for (path, expected) in cases {
        let found = apple_double_describes(path);
        assert_eq!(
            found
                .as_ref()
                .map(|(layout, path)| (*layout, path.as_str())),
            expected,
            "{path}"
        );
    }
}

/// Names propose and bytes decide, the same in every format: TAR reads the
/// members while it lists, the others when something needs them.
#[test]
fn every_format_associates_the_same_members() {
    for sequestered in [false, true] {
        for kind in KINDS {
            let folder = Folder::new();
            let sources = write_items(&folder, sequestered);
            let (_, snapshot) = create(&folder, kind, &sources, None);
            let prefix = if sequestered { "__MACOSX/" } else { "" };
            let a = member(&snapshot, &format!("{prefix}Notes/._a.txt"));
            let notes = member(&snapshot, &format!("{prefix}._Notes"));
            let lonely = member(&snapshot, &format!("{prefix}Notes/._lonely"));
            let plain = member(&snapshot, &format!("{prefix}Notes/._plain"));
            let context = format!("{kind:?}, sequestered {sequestered}");
            assert_eq!(
                a.target,
                AppleDoubleTarget::Entry {
                    entry_id: id(&snapshot, "Notes/a.txt")
                },
                "{context}"
            );
            assert_eq!(
                notes.target,
                AppleDoubleTarget::Entry {
                    entry_id: id(&snapshot, "Notes")
                },
                "{context}"
            );
            assert_eq!(lonely.target, AppleDoubleTarget::Missing, "{context}");
            assert_eq!(a.describes, "Notes/a.txt");
            let layout = if sequestered {
                AppleDoubleLayout::Sequestered
            } else {
                AppleDoubleLayout::Beside
            };
            assert_eq!(a.layout, layout);
            assert_eq!(
                snapshot.apple_double_describing(id(&snapshot, "Notes/a.txt")),
                [a.entry_id]
            );
            assert_eq!(
                snapshot.apple_double_describing(id(&snapshot, "Notes")),
                [notes.entry_id]
            );
            let listed = matches!(kind, Kind::Tar | Kind::TarGz);
            if listed {
                assert!(
                    matches!(a.content, AppleDoubleContent::Metadata { .. }),
                    "{context}"
                );
            } else {
                assert_eq!(a.content, AppleDoubleContent::NotRead, "{context}");
                assert_eq!(snapshot.apple_double(a.entry_id), None, "{context}");
                check_all(&snapshot).unwrap();
            }
            let a = member(&snapshot, &format!("{prefix}Notes/._a.txt"));
            // Every format says what the member carries, by kind and size.
            assert_eq!(
                a.content,
                AppleDoubleContent::Metadata {
                    summary: AppleDoubleSummary {
                        finder_info: true,
                        resource_fork_bytes: 4,
                        attributes: vec![AttributeSize {
                            name: "com.example.a".into(),
                            bytes: 5,
                        }],
                        other_records: Vec::new(),
                    }
                },
                "{context}"
            );
            assert_eq!(
                snapshot.apple_double(a.entry_id),
                Some(AppleDoubleOf::Entry(id(&snapshot, "Notes/a.txt"))),
                "{context}"
            );
            assert!(
                matches!(
                    member(&snapshot, &format!("{prefix}Notes/._lonely")).content,
                    AppleDoubleContent::Metadata { .. }
                ),
                "{context}"
            );
            // An orphan is inspectable but has nothing to apply to.
            assert_eq!(snapshot.apple_double(lonely.entry_id), None);
            // A `._` file without the header is not AppleDouble data in
            // every format, a TAR's listing included.
            let plain = snapshot.apple_double_member(plain.entry_id).unwrap();
            assert_eq!(
                plain.content,
                AppleDoubleContent::NotAppleDouble,
                "{context}"
            );
            assert_eq!(snapshot.apple_double(plain.entry_id), None);
        }
    }
}

/// Apply, Keep and Leave Out treat the members of every format alike. A
/// `._` file that is not verified metadata is an ordinary file whatever
/// the choice, and `__MACOSX` folders that held only members are not made.
#[test]
fn every_format_follows_the_same_policy() {
    for sequestered in [false, true] {
        for kind in KINDS {
            let folder = Folder::new();
            let sources = write_items(&folder, sequestered);
            let (_, snapshot) = create(&folder, kind, &sources, None);
            let prefix = if sequestered { "__MACOSX/" } else { "" };
            let context = format!("{kind:?}, sequestered {sequestered}");

            let left_out = folder.path("left-out");
            let report = extract(
                &snapshot,
                ExtractionSelection::All,
                &left_out,
                &choosing(AppleDoubleChoice::Skip),
            )
            .unwrap();
            assert!(report.error.is_none(), "{context}: {:?}", report.error);
            let mut expected = vec![
                "Notes/".to_owned(),
                "Notes/Sub/".into(),
                "Notes/Sub/b.txt".into(),
                "Notes/a.txt".into(),
                "Notes/plain".into(),
            ];
            expected.extend([
                format!("{prefix}Notes/._lonely"),
                format!("{prefix}Notes/._plain"),
            ]);
            if sequestered {
                expected.extend(["__MACOSX/".into(), "__MACOSX/Notes/".into()]);
            }
            expected.sort();
            assert_eq!(names(&left_out), expected, "{context}");
            for path in ["Notes/._a.txt", "._Notes"] {
                assert_eq!(
                    outcome(&report, &format!("{prefix}{path}")),
                    &AppleDoubleResult::Skipped {
                        reason: AppleDoubleSkip::LeftOut
                    },
                    "{context}"
                );
            }
            assert_eq!(report.apple_double.len(), 2, "{context}");

            let kept = folder.path("kept");
            let report = extract(
                &snapshot,
                ExtractionSelection::All,
                &kept,
                &choosing(AppleDoubleChoice::Keep),
            )
            .unwrap();
            assert!(report.error.is_none(), "{context}: {:?}", report.error);
            let files = tree(&kept);
            let bytes = |name: String| {
                files
                    .iter()
                    .find(|(path, _)| *path == name)
                    .unwrap_or_else(|| panic!("{context}: {name} written"))
                    .1
                    .clone()
            };
            assert_eq!(bytes(format!("{prefix}Notes/._a.txt")), file_member());
            assert_eq!(bytes(format!("{prefix}._Notes")), folder_member());
            assert_eq!(bytes(format!("{prefix}Notes/._plain")), b"just a file");
            assert!(matches!(
                outcome(&report, &format!("{prefix}Notes/._a.txt")),
                AppleDoubleResult::Kept { .. }
            ));

            let applied = folder.path("applied");
            let result = extract(
                &snapshot,
                ExtractionSelection::All,
                &applied,
                &choosing(AppleDoubleChoice::Apply),
            );
            #[cfg(target_os = "macos")]
            {
                let report = result.unwrap();
                assert!(report.error.is_none(), "{context}: {:?}", report.error);
                assert_eq!(names(&applied), expected, "{context}");
                let AppleDoubleResult::Applied { applied: names, .. } =
                    outcome(&report, &format!("{prefix}Notes/._a.txt"))
                else {
                    panic!("{context}: ._a.txt applied")
                };
                assert_eq!(
                    names,
                    &[
                        "com.example.a",
                        "com.apple.FinderInfo",
                        "com.apple.ResourceFork"
                    ]
                );
                let a = applied.join("Notes/a.txt");
                assert_eq!(fs::read(&a).unwrap(), b"alpha");
                assert_eq!(attribute(&a, "com.example.a").unwrap(), b"first");
                assert_eq!(
                    attribute(&a, "com.apple.FinderInfo").unwrap(),
                    finder(b"TEXTttxt")
                );
                assert_eq!(attribute(&a, "com.apple.ResourceFork").unwrap(), b"fork");
                assert_eq!(
                    attribute(&applied.join("Notes"), "com.example.folder").unwrap(),
                    b"folder attr"
                );
                assert_eq!(
                    attribute(&applied.join("Notes/._lonely"), "com.example.x"),
                    None
                );
            }
            #[cfg(not(target_os = "macos"))]
            assert!(matches!(result, Err(ArchiveError::Unsupported(_))));
        }
    }
}

/// With Apply, a selected file or folder brings its verified members, even
/// a folder's member outside the selected subtree. Selecting a member alone
/// writes nothing, and Keep and Leave Out keep the selection as it is.
#[test]
fn a_selection_brings_its_members_only_when_they_are_applied() {
    for (kind, sequestered) in [
        (Kind::Zip, true),
        (Kind::Zip, false),
        (Kind::SevenZip, true),
        (Kind::Rar { solid: true }, false),
        (Kind::TarGz, false),
    ] {
        let folder = Folder::new();
        let sources = write_items(&folder, sequestered);
        let (_, snapshot) = create(&folder, kind, &sources, None);
        let prefix = if sequestered { "__MACOSX/" } else { "" };
        let context = format!("{kind:?}, sequestered {sequestered}");
        let a = id(&snapshot, "Notes/a.txt");
        let notes = id(&snapshot, "Notes");
        let a_member = id(&snapshot, &format!("{prefix}Notes/._a.txt"));

        let output = folder.path("member-only");
        let report = extract(
            &snapshot,
            ExtractionSelection::ExactEntries(vec![a_member]),
            &output,
            &choosing(AppleDoubleChoice::Skip),
        )
        .unwrap();
        assert!(names(&output).is_empty(), "{context}");
        assert_eq!(report.files_written, 0);

        let output = folder.path("kept-file");
        let report = extract(
            &snapshot,
            ExtractionSelection::Entries(vec![a]),
            &output,
            &choosing(AppleDoubleChoice::Keep),
        )
        .unwrap();
        assert_eq!(names(&output), ["Notes/", "Notes/a.txt"], "{context}");
        assert!(report.apple_double.is_empty(), "{context}");

        let plan = preview_extraction(
            &snapshot,
            &ExtractionSelection::Entries(vec![notes]),
            &folder.path("folder-review"),
            &choosing(AppleDoubleChoice::Skip),
            &ExtractionLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap();
        // The folder's own member is outside the subtree and is not added;
        // the members inside it are left out.
        assert!(
            plan.apple_double
                .iter()
                .all(|item| item.path != format!("{prefix}._Notes")),
            "{context}"
        );

        #[cfg(target_os = "macos")]
        {
            let output = folder.path("applied-file");
            let report = extract(
                &snapshot,
                ExtractionSelection::Entries(vec![a]),
                &output,
                &choosing(AppleDoubleChoice::Apply),
            )
            .unwrap();
            assert_eq!(names(&output), ["Notes/", "Notes/a.txt"], "{context}");
            assert!(matches!(
                outcome(&report, &format!("{prefix}Notes/._a.txt")),
                AppleDoubleResult::Applied { .. }
            ));
            assert_eq!(
                attribute(&output.join("Notes/a.txt"), "com.example.a").unwrap(),
                b"first"
            );

            let output = folder.path("applied-folder");
            let report = extract(
                &snapshot,
                ExtractionSelection::Entries(vec![notes]),
                &output,
                &choosing(AppleDoubleChoice::Apply),
            )
            .unwrap();
            assert!(report.error.is_none(), "{context}: {:?}", report.error);
            assert!(matches!(
                outcome(&report, &format!("{prefix}._Notes")),
                AppleDoubleResult::Applied { .. }
            ));
            assert_eq!(
                attribute(&output.join("Notes"), "com.example.folder").unwrap(),
                b"folder attr",
                "{context}"
            );
            assert!(!names(&output).iter().any(|name| name.contains("._a.txt")));
        }
    }
}

/// Applied metadata goes to the item as written: a Keep Both copy gets it,
/// a skipped file and a folder that existed keep their own.
#[cfg(target_os = "macos")]
#[test]
fn metadata_follows_the_outputs_after_conflicts_are_resolved() {
    use crate::archive::{ConflictChoice, Placement};
    for kind in [Kind::Zip, Kind::Rar { solid: true }] {
        let folder = Folder::new();
        let sources = write_items(&folder, true);
        let (_, snapshot) = create(&folder, kind, &sources, None);
        let output = folder.path("existing");
        fs::create_dir_all(output.join("Notes")).unwrap();
        fs::write(output.join("Notes/a.txt"), b"mine").unwrap();
        let options = ExtractionOptions {
            placement: Placement::ExistingDirectory,
            files: ConflictChoice::KeepBoth,
            ..choosing(AppleDoubleChoice::Apply)
        };
        let report = extract(&snapshot, ExtractionSelection::All, &output, &options).unwrap();
        assert!(report.error.is_none(), "{:?}", report.error);
        let kept = report
            .apple_double
            .iter()
            .find(|outcome| outcome.path == "__MACOSX/Notes/._a.txt")
            .unwrap();
        assert!(matches!(kept.result, AppleDoubleResult::Applied { .. }));
        assert_ne!(kept.describes, "Notes/a.txt");
        let copy = output.join(&kept.describes);
        assert_eq!(fs::read(&copy).unwrap(), b"alpha");
        assert_eq!(attribute(&copy, "com.example.a").unwrap(), b"first");
        assert_eq!(
            attribute(&output.join("Notes/a.txt"), "com.example.a"),
            None
        );
        assert_eq!(
            outcome(&report, "__MACOSX/._Notes"),
            &AppleDoubleResult::Skipped {
                reason: AppleDoubleSkip::Existed
            }
        );
        assert_eq!(attribute(&output.join("Notes"), "com.example.folder"), None);

        let skipped = folder.path("skipped");
        fs::create_dir_all(skipped.join("Notes")).unwrap();
        fs::write(skipped.join("Notes/a.txt"), b"mine").unwrap();
        let options = ExtractionOptions {
            placement: Placement::ExistingDirectory,
            files: ConflictChoice::Skip,
            ..choosing(AppleDoubleChoice::Apply)
        };
        let report = extract(&snapshot, ExtractionSelection::All, &skipped, &options).unwrap();
        assert_eq!(
            outcome(&report, "__MACOSX/Notes/._a.txt"),
            &AppleDoubleResult::Skipped {
                reason: AppleDoubleSkip::NotWritten
            }
        );
        assert_eq!(fs::read(skipped.join("Notes/a.txt")).unwrap(), b"mine");
        assert_eq!(
            attribute(&skipped.join("Notes/a.txt"), "com.example.a"),
            None
        );
    }
}

/// A flat extraction applies file metadata to the flattened name and has
/// no folder to apply a folder's metadata to.
#[cfg(target_os = "macos")]
#[test]
fn a_flat_extraction_applies_to_the_flattened_files() {
    let folder = Folder::new();
    let sources = write_items(&folder, true);
    let (_, snapshot) = create(&folder, Kind::Zip, &sources, None);
    let output = folder.path("flat");
    let options = ExtractionOptions {
        flatten: true,
        ..choosing(AppleDoubleChoice::Apply)
    };
    let report = extract(&snapshot, ExtractionSelection::All, &output, &options).unwrap();
    assert!(report.error.is_none(), "{:?}", report.error);
    assert_eq!(
        attribute(&output.join("a.txt"), "com.example.a").unwrap(),
        b"first"
    );
    assert_eq!(
        outcome(&report, "__MACOSX/._Notes"),
        &AppleDoubleResult::Skipped {
            reason: AppleDoubleSkip::NotExtracted
        }
    );
}

/// Two members for one item, or two items for one member, attach to
/// nothing: both stay ordinary files.
#[test]
fn ambiguous_members_are_ordinary_files() {
    let folder = Folder::new();
    let sources = write_items(&folder, true);
    folder.write("items/Notes/._a.txt", &file_member());
    let (_, snapshot) = create(&folder, Kind::Zip, &sources, None);
    check_all(&snapshot).unwrap();
    let beside = member(&snapshot, "Notes/._a.txt");
    let sequestered = member(&snapshot, "__MACOSX/Notes/._a.txt");
    let AppleDoubleTarget::Ambiguous { items, members } = &beside.target else {
        panic!("ambiguous: {:?}", beside.target)
    };
    assert_eq!(items, &[id(&snapshot, "Notes/a.txt")]);
    assert_eq!(members.len(), 2);
    assert!(
        matches!(beside.content, AppleDoubleContent::Metadata { .. }),
        "{:?}",
        beside.content
    );
    assert_eq!(snapshot.apple_double(beside.entry_id), None);
    assert_eq!(snapshot.apple_double(sequestered.entry_id), None);
    assert_eq!(
        snapshot
            .apple_double_describing(id(&snapshot, "Notes/a.txt"))
            .len(),
        2
    );
    let output = folder.path("out");
    let report = extract(
        &snapshot,
        ExtractionSelection::All,
        &output,
        &choosing(AppleDoubleChoice::Skip),
    )
    .unwrap();
    let written = names(&output);
    assert!(written.contains(&"Notes/._a.txt".to_owned()));
    assert!(written.contains(&"__MACOSX/Notes/._a.txt".to_owned()));
    assert!(
        report
            .apple_double
            .iter()
            .all(|outcome| !outcome.path.ends_with("._a.txt"))
    );
}

/// Finder's Compress and `ditto` on macOS 27.2.1 (build 26B131) wrote these
/// ZIPs from a folder `root` holding `Notes/a.txt` (Finder info `TEXTttxt`,
/// `com.example.note`), `Notes/b.txt` (an 8-byte resource fork),
/// `Notes/Sub/d.txt` (`_kMDItemUserTags` and `kMDItemWhereFroms` binary
/// property lists from Python's plistlib), `Notes/Sub` (`com.example.sub`)
/// and `Notes` (`com.example.folder`, and Finder info whose last byte is
/// `0x0c`);
/// macOS added `com.apple.provenance`:
///
/// ```sh
/// ditto -c -k root ditto-beside.zip
/// ditto -c -k --sequesterRsrc root ditto-sequestered.zip
/// ```
///
/// `ditto` writes each folder's member after the folder's contents and
/// each file's member after the file.
const DITTO_BESIDE: &str =
    include_str!("../../../../tests/fixtures/ditto-macos-appledouble-beside.zip.hex");
const DITTO_SEQUESTERED: &str =
    include_str!("../../../../tests/fixtures/ditto-macos-appledouble-sequestered.zip.hex");

#[test]
fn zips_from_ditto_associate_and_extract_their_metadata() {
    for (fixture, prefix) in [(DITTO_BESIDE, ""), (DITTO_SEQUESTERED, "__MACOSX/")] {
        let folder = Folder::new();
        let archive = folder.write("ditto.zip", &unhex(fixture));
        let snapshot = open(&archive);
        check_all(&snapshot).unwrap();
        for (path, item) in [
            ("Notes/._a.txt", "Notes/a.txt"),
            ("Notes/._b.txt", "Notes/b.txt"),
            ("Notes/Sub/._d.txt", "Notes/Sub/d.txt"),
            ("Notes/._Sub", "Notes/Sub"),
            ("._Notes", "Notes"),
        ] {
            let found = member(&snapshot, &format!("{prefix}{path}"));
            assert!(
                matches!(found.content, AppleDoubleContent::Metadata { .. }),
                "{prefix}{path}"
            );
            assert_eq!(
                snapshot.apple_double(found.entry_id),
                Some(AppleDoubleOf::Entry(id(&snapshot, item))),
                "{prefix}{path}"
            );
        }
        let output = folder.path("left-out");
        let report = extract(
            &snapshot,
            ExtractionSelection::All,
            &output,
            &choosing(AppleDoubleChoice::Skip),
        )
        .unwrap();
        assert!(report.error.is_none(), "{:?}", report.error);
        assert_eq!(
            tree(&output),
            [
                ("Notes/".to_owned(), Vec::new()),
                ("Notes/Sub/".to_owned(), Vec::new()),
                ("Notes/Sub/d.txt".to_owned(), b"delta\n".to_vec()),
                ("Notes/a.txt".to_owned(), b"alpha\n".to_vec()),
                ("Notes/b.txt".to_owned(), b"bravo\n".to_vec()),
            ]
        );
        assert_eq!(report.apple_double.len(), 5);
        if !prefix.is_empty() {
            assert!(
                report
                    .skipped
                    .iter()
                    .any(|skip| skip.reason == SkipReason::MacMetadataFolder)
            );
        }
        #[cfg(target_os = "macos")]
        {
            let output = folder.path("applied");
            let report = extract(
                &snapshot,
                ExtractionSelection::All,
                &output,
                &choosing(AppleDoubleChoice::Apply),
            )
            .unwrap();
            assert!(report.error.is_none(), "{:?}", report.error);
            let a = output.join("Notes/a.txt");
            assert_eq!(
                attribute(&a, "com.example.note").unwrap(),
                b"tagged by test"
            );
            assert_eq!(
                attribute(&a, "com.apple.FinderInfo").unwrap(),
                finder(b"TEXTttxt")
            );
            assert_eq!(
                attribute(&output.join("Notes/b.txt"), "com.apple.ResourceFork").unwrap(),
                [1, 2, 3, 4, 5, 6, 7, 8]
            );
            assert_eq!(
                attribute(&output.join("Notes"), "com.example.folder").unwrap(),
                b"folder attr"
            );
            assert_eq!(
                attribute(&output.join("Notes/Sub"), "com.example.sub").unwrap(),
                b"sub attr"
            );
            let tags = attribute(
                &output.join("Notes/Sub/d.txt"),
                "com.apple.metadata:_kMDItemUserTags",
            )
            .unwrap();
            assert!(tags.starts_with(b"bplist00"));
            assert_eq!(names(&output).len(), 5);
        }
    }
}

/// An encrypted member waits for the password, and a wrong or missing one
/// never makes it metadata.
#[test]
fn an_encrypted_member_is_locked_until_the_password_is_given() {
    let folder = Folder::new();
    let sources = write_items(&folder, false);
    let (_, snapshot) = create(&folder, Kind::Rar { solid: true }, &sources, Some("secret"));
    let a = id(&snapshot, "Notes/._a.txt");
    assert_eq!(
        snapshot.apple_double_member(a).unwrap().content,
        AppleDoubleContent::Locked
    );
    // Nothing locked is read: the check passes over it.
    check_all(&snapshot).unwrap();
    assert_eq!(snapshot.apple_double(a), None);
    snapshot
        .unlock(
            &ArchivePassword::new("secret".into()).unwrap(),
            Some(a),
            &CancellationToken::new(),
        )
        .unwrap();
    assert_eq!(
        snapshot.apple_double_member(a).unwrap().content,
        AppleDoubleContent::NotRead
    );
    check_all(&snapshot).unwrap();
    assert_eq!(
        snapshot.apple_double(a),
        Some(AppleDoubleOf::Entry(id(&snapshot, "Notes/a.txt")))
    );
}

/// Damaged bytes are unreadable, not metadata; a canceled or changed
/// archive records nothing.
#[test]
fn damage_cancellation_and_replacement_record_no_metadata() {
    let folder = Folder::new();
    let sources = write_items(&folder, false);
    let options = CreateOptions {
        compression: crate::archive::CreateCompression::Stored,
        ..CreateOptions::default()
    };
    let cancel = CancellationToken::new();
    let inputs = plan_new_archive_inputs(&sources, &InputLimits::default(), &cancel).unwrap();
    let archive = folder.path("stored.zip");
    create_archive_encrypted(
        &inputs,
        &archive,
        &options,
        None,
        &StreamLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    let mut bytes = fs::read(&archive).unwrap();
    let member_bytes = file_member();
    let at = bytes
        .windows(member_bytes.len())
        .position(|window| window == member_bytes.as_slice())
        .unwrap();
    // The attribute value `first` inside the stored member.
    let value = at + member_bytes.windows(5).position(|w| w == b"first").unwrap();
    bytes[value] ^= 0x20;
    let damaged = folder.write("damaged.zip", &bytes);
    let snapshot = open(&damaged);
    check_all(&snapshot).unwrap();
    let a = member(&snapshot, "Notes/._a.txt");
    assert!(
        matches!(a.content, AppleDoubleContent::Unreadable { .. }),
        "{:?}",
        a.content
    );
    assert_eq!(snapshot.apple_double(a.entry_id), None);

    let snapshot = open(&archive);
    let canceled = CancellationToken::new();
    canceled.cancel();
    let ids: Vec<EntryId> = snapshot.entries.iter().map(|entry| entry.id).collect();
    assert_eq!(
        check_apple_double(
            &snapshot,
            ids.clone(),
            &StreamLimits::user_started(),
            &canceled,
            &WorkProgressSink::default(),
        ),
        Err(ArchiveError::Cancelled)
    );
    assert_eq!(
        member(&snapshot, "Notes/._a.txt").content,
        AppleDoubleContent::NotRead
    );
    // Another archive at the same path.
    let (_, other) = create(&folder, Kind::Zip, &sources, None);
    drop(other);
    fs::copy(folder.path(Kind::Zip.name()), &archive).unwrap();
    assert!(check_all(&snapshot).is_err());
    assert_eq!(
        member(&snapshot, "Notes/._a.txt").content,
        AppleDoubleContent::NotRead
    );
}

/// Reading a member for the inspector returns its exact bytes and records
/// what they hold for the extraction to use.
#[test]
fn reading_a_member_returns_its_exact_bytes() {
    let folder = Folder::new();
    let sources = write_items(&folder, true);
    let (_, snapshot) = create(&folder, Kind::SevenZip, &sources, None);
    let a = id(&snapshot, "__MACOSX/Notes/._a.txt");
    let bytes = read_apple_double(
        &snapshot,
        a,
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(bytes, file_member());
    assert!(
        matches!(
            member(&snapshot, "__MACOSX/Notes/._a.txt").content,
            AppleDoubleContent::Metadata { .. }
        ),
        "{:?}",
        member(&snapshot, "__MACOSX/Notes/._a.txt").content
    );
}

/// Keep plans each verified member as an output at its own path.
#[test]
fn the_plan_keeps_kept_members_as_outputs() {
    let folder = Folder::new();
    let sources = write_items(&folder, false);
    let (_, snapshot) = create(&folder, Kind::Zip, &sources, None);
    let plan = preview_extraction(
        &snapshot,
        &ExtractionSelection::All,
        &folder.path("review"),
        &choosing(AppleDoubleChoice::Keep),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let a = plan
        .apple_double
        .iter()
        .find(|item| item.path == "Notes/._a.txt")
        .unwrap();
    assert_eq!(
        a.action,
        AppleDoubleAction::Keep {
            written: "Notes/._a.txt".into()
        }
    );
}

/// The inspector's reading of members that macOS wrote (#554): the same
/// values whichever layout holds them, each with its exact bytes.
#[test]
fn ditto_members_inspect_to_their_values() {
    use crate::archive::{PlistValue, ValueView, inspect_apple_double};
    for (fixture, prefix) in [(DITTO_BESIDE, ""), (DITTO_SEQUESTERED, "__MACOSX/")] {
        let folder = Folder::new();
        let archive = folder.write("ditto.zip", &unhex(fixture));
        let snapshot = open(&archive);
        let read = |path: &str| {
            read_apple_double(
                &snapshot,
                id(&snapshot, &format!("{prefix}{path}")),
                &StreamLimits::default(),
                &CancellationToken::new(),
                &mut |_| {},
            )
            .unwrap()
        };
        let a = read("Notes/._a.txt");
        let inspection = inspect_apple_double(&a, Some(false));
        assert_eq!(inspection.not_metadata, None);
        let info = inspection.finder_info.unwrap();
        assert_eq!(info.fields[0].value, "“TEXT”");
        assert_eq!(info.fields[1].value, "“ttxt”");
        let note = &inspection.attributes[1];
        assert_eq!(note.name, "com.example.note");
        assert_eq!(note.span.of(&a), b"tagged by test");
        assert_eq!(inspection.attributes[0].name, "com.apple.provenance");
        assert_eq!(
            inspection.attributes[0].not_applied,
            Some("the system manages it")
        );
        assert_eq!(inspection.resource_fork, None);

        let b = read("Notes/._b.txt");
        let fork = inspect_apple_double(&b, Some(false)).resource_fork.unwrap();
        assert_eq!(fork.of(&b), [1, 2, 3, 4, 5, 6, 7, 8]);

        let d = read("Notes/Sub/._d.txt");
        let inspection = inspect_apple_double(&d, Some(false));
        assert!(inspection.finder_info.unwrap().empty);
        let tags = &inspection.attributes[0];
        assert_eq!(tags.name, "com.apple.metadata:_kMDItemUserTags");
        assert_eq!(tags.meaning.as_deref(), Some("Tags: Red (Red), Work"));
        assert_eq!(
            tags.value,
            ValueView::Plist {
                root: PlistValue::Array(vec![
                    PlistValue::String("Red\n6".into()),
                    PlistValue::String("Work".into()),
                ])
            }
        );
        assert!(tags.span.of(&d).starts_with(b"bplist00"));
        assert_eq!(
            inspection.attributes[1].meaning.as_deref(),
            Some("Where from: https://example.com/d.txt, https://example.com/")
        );

        let notes = read("._Notes");
        let inspection = inspect_apple_double(&notes, Some(true));
        let info = inspection.finder_info.unwrap();
        assert!(info.folder);
        assert_eq!(info.fields[0].name, "Window");
        let put_away = info
            .fields
            .iter()
            .find(|field| field.name == "Put-away folder")
            .unwrap();
        assert_eq!(
            (put_away.value.as_str(), put_away.raw.as_str()),
            ("12", "0000000c")
        );
    }
}

/// A staged rename changes which members are AppleDouble files: the
/// snapshot with the staged names builds its own index, and the archive's
/// own snapshot keeps the index of its stored names, in either order.
#[test]
fn staged_names_decide_which_members_are_metadata() {
    use crate::archive::{Renames, Utf8Conversions, project_names};
    let folder = Folder::new();
    let sources = write_items(&folder, false);
    let (_, snapshot) = create(&folder, Kind::Zip, &sources, None);
    let snapshot = Arc::new(snapshot);
    let a = id(&snapshot, "Notes/a.txt");
    let member = id(&snapshot, "Notes/._a.txt");
    let removed = BTreeSet::new();
    let utf8 = Utf8Conversions::new();
    let mut renamed = Renames::new();
    renamed.insert(member, Arc::from("Notes/keep-me.bin"));
    let edits = crate::archive::ArchiveEdits {
        removed: &removed,
        renamed: &renamed,
        utf8: &utf8,
        archive_comment: None,
        new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
        files: &crate::archive::NO_STAGED_FILES,
    };
    let cancel = CancellationToken::new();

    // The stored names build the index first, as the Kind column does.
    assert_eq!(snapshot.apple_double(member), None);
    assert!(snapshot.apple_double_member(member).is_some());
    let projected = project_names(&snapshot, edits, &cancel).unwrap();
    assert_eq!(projected.apple_double_member(member), None);
    assert!(projected.apple_double_describing(a).is_empty());
    for choice in [AppleDoubleChoice::Apply, AppleDoubleChoice::Skip] {
        if choice == AppleDoubleChoice::Apply && !cfg!(target_os = "macos") {
            continue;
        }
        let output = folder.path(&format!("renamed-{choice:?}"));
        let report = extract(
            &projected,
            ExtractionSelection::All,
            &output,
            &choosing(choice),
        )
        .unwrap();
        assert!(
            report
                .apple_double
                .iter()
                .all(|outcome| outcome.path != "Notes/keep-me.bin"),
            "{:?}",
            report.apple_double
        );
        let written = fs::read(output.join("Notes/keep-me.bin"))
            .unwrap_or_else(|_| panic!("keep-me.bin is written: {:?}", names(&output)));
        assert_eq!(written, file_member());
    }

    // The staged names build the index first; the stored names still
    // make the member metadata, as after Undo.
    let fresh = Arc::new(open(Path::new(snapshot.path())));
    let projected = project_names(&fresh, edits, &cancel).unwrap();
    assert_eq!(projected.apple_double_member(member), None);
    assert!(fresh.apple_double_member(member).is_some());
    assert_eq!(fresh.apple_double_describing(a), [member]);
}

/// Reading the members before a review or an extraction is a named phase
/// with the members counted and the bytes decoded, and Cancel stops it
/// with nothing written and nothing remembered.
#[test]
fn reading_metadata_reports_progress_and_can_be_canceled() {
    use crate::archive::{ExtractionPhase, ExtractionProgress, preview_extraction_with_progress};
    let folder = Folder::new();
    let sources = write_items(&folder, false);
    for kind in [Kind::Zip, Kind::Rar { solid: true }] {
        let (path, snapshot) = create(&folder, kind, &sources, None);
        let reading = |samples: &[ExtractionProgress]| -> Vec<ExtractionProgress> {
            samples
                .iter()
                .filter(|sample| sample.phase == ExtractionPhase::ReadingMetadata)
                .cloned()
                .collect()
        };
        // The review reads them.
        let mut samples = Vec::new();
        preview_extraction_with_progress(
            &snapshot,
            &ExtractionSelection::All,
            &folder.path(&format!("review-{}", kind.name())),
            &choosing(AppleDoubleChoice::Skip),
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |sample| samples.push(sample),
        )
        .unwrap();
        let read = reading(&samples);
        let last = read.last().expect("reading metadata is reported");
        assert_eq!(last.total_entries, 4, "{kind:?}");
        assert_eq!(last.completed_entries, 4, "{kind:?}");
        assert!(last.bytes_written > 0, "{kind:?}");
        assert!(read.iter().any(|sample| sample.current_entry.is_some()));

        // An extraction that has not been reviewed reads them; Cancel
        // stops it before anything is written or remembered.
        let fresh = open(&path);
        let cancel = CancellationToken::new();
        let output = folder.path(&format!("canceled-{}", kind.name()));
        let result = extract_archive_with(
            &fresh,
            &ExtractionSelection::All,
            &output,
            &choosing(AppleDoubleChoice::Skip),
            &ExtractionLimits::default(),
            &cancel,
            &mut |sample| {
                if sample.phase == ExtractionPhase::ReadingMetadata {
                    cancel.cancel();
                }
            },
        );
        assert!(
            matches!(result, Err(ArchiveError::Cancelled)),
            "{kind:?}: {result:?}"
        );
        assert!(!output.exists(), "{kind:?}");
        assert!(
            fresh
                .apple_double_members()
                .iter()
                .all(|member| member.content == AppleDoubleContent::NotRead),
            "{kind:?}"
        );
    }
}

/// Keep writes every member with its exact bytes whatever they hold, so
/// neither its review nor its extraction reads them first, and each member
/// of an item is still listed as kept.
#[test]
fn keep_does_not_read_members_first() {
    use crate::archive::{ExtractionPhase, preview_extraction_with_progress};
    let folder = Folder::new();
    let sources = write_items(&folder, false);
    for kind in [Kind::Zip, Kind::Rar { solid: true }] {
        let (path, snapshot) = create(&folder, kind, &sources, None);
        let unread = |snapshot: &ArchiveSnapshot| {
            snapshot
                .apple_double_members()
                .iter()
                .all(|member| member.content == AppleDoubleContent::NotRead)
        };
        let mut phases = Vec::new();
        let preview = preview_extraction_with_progress(
            &snapshot,
            &ExtractionSelection::All,
            &folder.path(&format!("keep-review-{}", kind.name())),
            &choosing(AppleDoubleChoice::Keep),
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |sample| phases.push(sample.phase),
        )
        .unwrap();
        assert!(
            !phases.contains(&ExtractionPhase::ReadingMetadata),
            "{kind:?}"
        );
        assert!(unread(&snapshot), "{kind:?}");
        let mut kept: Vec<&str> = preview
            .apple_double
            .iter()
            .map(|item| item.path.as_str())
            .collect();
        kept.sort_unstable();
        assert_eq!(
            kept,
            ["._Notes", "Notes/._a.txt", "Notes/._plain"],
            "{kind:?}"
        );

        let fresh = open(&path);
        let output = folder.path(&format!("keep-{}", kind.name()));
        let report = extract(
            &fresh,
            ExtractionSelection::All,
            &output,
            &choosing(AppleDoubleChoice::Keep),
        )
        .unwrap();
        assert!(report.error.is_none(), "{kind:?}: {:?}", report.error);
        assert!(unread(&fresh), "{kind:?}");
        assert_eq!(
            fs::read(output.join("Notes/._a.txt")).unwrap(),
            file_member()
        );
        assert_eq!(
            fs::read(output.join("Notes/._lonely")).unwrap(),
            orphan_member()
        );
        assert!(matches!(
            outcome(&report, "Notes/._a.txt"),
            AppleDoubleResult::Kept { .. }
        ));
    }
}

/// Apply reads the member of a selected file although its row was not
/// selected. When that member cannot be read, here because it uses a
/// compression method ArcForge does not decode, the file is still
/// extracted, as with Leave Out, and the report says its metadata could
/// not be read.
#[test]
fn an_unreadable_member_of_a_selected_file_does_not_stop_apply() {
    use std::io::Write as _;
    let folder = Folder::new();
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, data) in [("a.txt", b"alpha".to_vec()), ("._a.txt", file_member())] {
        writer.start_file(name, options).unwrap();
        writer.write_all(&data).unwrap();
    }
    let mut bytes = writer.finish().unwrap().into_inner();
    // Method 97 (WavPack) for `._a.txt`, in its local and central headers.
    for signature in [&b"PK\x03\x04"[..], &b"PK\x01\x02"[..]] {
        let method = if signature[2] == 3 { 8 } else { 10 };
        let name = if signature[2] == 3 { 30 } else { 46 };
        let mut at = 0;
        while let Some(found) = bytes[at..]
            .windows(4)
            .position(|window| window == signature)
        {
            let header = at + found;
            if bytes[header + name..].starts_with(b"._a.txt") {
                bytes[header + method..header + method + 2].copy_from_slice(&97_u16.to_le_bytes());
            }
            at = header + 4;
        }
    }
    let archive = folder.write("method.zip", &bytes);
    let snapshot = open(&archive);
    let a = id(&snapshot, "a.txt");
    for choice in [AppleDoubleChoice::Skip, AppleDoubleChoice::Apply] {
        if choice == AppleDoubleChoice::Apply && !cfg!(target_os = "macos") {
            continue;
        }
        let output = folder.path(&format!("selected-{choice:?}"));
        let report = extract(
            &snapshot,
            ExtractionSelection::Entries(vec![a]),
            &output,
            &choosing(choice),
        );
        let report = report.unwrap_or_else(|error| panic!("{choice:?}: {error:?}"));
        assert!(report.error.is_none(), "{choice:?}: {:?}", report.error);
        assert_eq!(fs::read(output.join("a.txt")).unwrap(), b"alpha");
        assert_eq!(names(&output), ["a.txt"], "{choice:?}");
        let unread: Vec<_> = report
            .warnings
            .iter()
            .filter(|warning| warning.contains("macOS metadata"))
            .collect();
        if choice == AppleDoubleChoice::Apply {
            assert_eq!(unread.len(), 1, "{:?}", report.warnings);
            assert!(unread[0].contains("\"._a.txt\""), "{}", unread[0]);
            assert!(unread[0].contains("method 97"), "{}", unread[0]);
            #[cfg(target_os = "macos")]
            assert_eq!(attribute(&output.join("a.txt"), "com.example.a"), None);
            // Apply read the member: it is unreadable, and the inspector
            // and `info` say why.
            let member = member(&snapshot, "._a.txt");
            assert!(
                matches!(&member.content, AppleDoubleContent::Unreadable { reason } if reason.contains("method 97")),
                "{:?}",
                member.content
            );
        } else {
            assert!(unread.is_empty(), "{:?}", report.warnings);
        }
    }
}

/// A member stored after its file is applied once the file's metadata is
/// restored. The file keeps the archive's modified time, which setting a
/// resource fork moves to now, and its read-only mode, under which macOS
/// refuses the metadata. The report names what was applied, as when the
/// member comes first (#591). Only macOS applies members.
#[cfg(target_os = "macos")]
#[test]
fn a_member_after_its_file_keeps_the_restored_time_and_mode() {
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, UNIX_EPOCH};

    // 2020-01-01 00:00:00 UTC, an even second for ZIP.
    let time = UNIX_EPOCH + Duration::from_secs(1_577_836_800);
    let attributes = build([0; 32], &[("com.example.a", b"first")], b"");
    let fork = build(finder(b"TEXTttxt"), &[("com.example.a", b"first")], b"fork");
    // The file, its mode, its member, and what the member applies.
    let files: [(&str, u32, &[u8], &[&str]); 3] = [
        ("attributes.txt", 0o644, &attributes, &["com.example.a"]),
        (
            "fork.txt",
            0o644,
            &fork,
            &[
                "com.example.a",
                "com.apple.FinderInfo",
                "com.apple.ResourceFork",
            ],
        ),
        (
            "locked.txt",
            0o444,
            &fork,
            &[
                "com.example.a",
                "com.apple.FinderInfo",
                "com.apple.ResourceFork",
            ],
        ),
    ];
    // Every difference, so that one run shows them all.
    let mut differences = Vec::new();
    for kind in [
        Kind::Zip,
        Kind::Rar { solid: false },
        Kind::Rar { solid: true },
    ] {
        let folder = Folder::new();
        for (name, mode, member, _) in files {
            let path = folder.write(&format!("items/Notes/{name}"), name.as_bytes());
            fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(time)
                .unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
            folder.write(&format!("items/__MACOSX/Notes/._{name}"), member);
        }
        let base = folder.path("items");
        let (_, snapshot) = create(
            &folder,
            kind,
            &[base.join("Notes"), base.join("__MACOSX")],
            None,
        );
        // Each member is stored after its file.
        for (name, ..) in files {
            assert!(
                id(&snapshot, &format!("Notes/{name}"))
                    < id(&snapshot, &format!("__MACOSX/Notes/._{name}"))
            );
        }
        let output = folder.path("out");
        let passes = crate::archive::extraction::decode_passes::count();
        let report = extract(
            &snapshot,
            ExtractionSelection::All,
            &output,
            &ExtractionOptions {
                preserve_metadata: true,
                ..choosing(AppleDoubleChoice::Apply)
            },
        )
        .unwrap();
        assert!(report.error.is_none(), "{kind:?}: {:?}", report.error);
        // The three files and Notes.
        let counts = report.metadata.as_ref().unwrap();
        assert_eq!(
            (
                counts.modification_times_restored,
                counts.permissions_restored
            ),
            (4, 4),
            "{kind:?}"
        );
        // The solid RAR keeps its decoder after reading the members, moves
        // the files it staged into place, and applies the members to them
        // later (#578): it must end the same.
        if matches!(kind, Kind::Rar { solid: true }) {
            assert_eq!(
                crate::archive::extraction::decode_passes::count() - passes,
                1
            );
        }
        assert_eq!(report.warnings, Vec::<String>::new(), "{kind:?}");
        for (name, mode, _, applied) in files {
            let path = output.join("Notes").join(name);
            let metadata = fs::metadata(&path).unwrap();
            if metadata.modified().unwrap() != time {
                differences.push(format!(
                    "{kind:?} {name}: modified {:?}",
                    metadata.modified()
                ));
            }
            if metadata.permissions().mode() & 0o7777 != mode {
                differences.push(format!(
                    "{kind:?} {name}: mode {:o}",
                    metadata.permissions().mode()
                ));
            }
            if attribute(&path, "com.example.a").as_deref() != Some(&b"first"[..]) {
                differences.push(format!("{kind:?} {name}: no com.example.a"));
            }
            let expected = AppleDoubleResult::Applied {
                applied: applied.iter().map(|name| (*name).to_owned()).collect(),
                not_applied: Vec::new(),
            };
            let reported = outcome(&report, &format!("__MACOSX/Notes/._{name}"));
            if reported != &expected {
                differences.push(format!("{kind:?} {name}: reported {reported:?}"));
            }
        }
        assert_eq!(
            attribute(&output.join("Notes/fork.txt"), "com.apple.ResourceFork").unwrap(),
            b"fork"
        );
    }
    assert_eq!(differences, Vec::<String>::new());
}
