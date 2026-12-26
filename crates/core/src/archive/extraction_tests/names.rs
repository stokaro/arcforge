//! Outputs whose name in the archive cannot be used at the destination
//! (#990): they get another one, and nothing is asked (#1059).

use super::*;

fn names(names: NameChoice) -> ExtractionOptions {
    ExtractionOptions {
        names,
        ..ExtractionOptions::default()
    }
}

fn into_existing(options: ExtractionOptions) -> ExtractionOptions {
    ExtractionOptions {
        placement: Placement::ExistingDirectory,
        ..options
    }
}

impl Fixture {
    fn extract_as(&self, options: &ExtractionOptions) -> Result<ExtractionReport, ArchiveError> {
        self.extract_hooked(options, None)
    }

    fn extract_hooked(
        &self,
        options: &ExtractionOptions,
        hook: Option<TestHook<'_>>,
    ) -> Result<ExtractionReport, ArchiveError> {
        extract_impl(
            &self.snapshot(),
            &ExtractionSelection::All,
            &self.output(),
            options,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
            hook,
        )
    }

    fn preview_as(&self, options: &ExtractionOptions) -> Result<ExtractionPreview, ArchiveError> {
        preview_extraction(
            &self.snapshot(),
            &ExtractionSelection::All,
            &self.output(),
            options,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
        )
    }

    /// Extract with `options`, and check that the preview gives the same
    /// names.
    fn extract_as_previewed(&self, options: &ExtractionOptions) -> ExtractionReport {
        let preview = self.preview_as(options).unwrap();
        assert_eq!(preview.blocked, 0, "{:?}", preview.items);
        let report = self.extract_as(options).unwrap();
        assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
        assert_eq!(report.changed_names, preview.changed_names);
        report
    }

    fn read(&self, path: &str) -> Vec<u8> {
        let path = self.output().join(path);
        fs::read(&path).unwrap_or_else(|error| panic!("{path:?}: {error}"))
    }

    /// Put a file at `path` that has nothing to do with the archive.
    fn mine(&self, path: &str) {
        let path = self.output().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"mine").unwrap();
    }

    /// The paths of everything that was extracted, folders with a slash.
    fn tree(&self) -> Vec<String> {
        let mut found = Vec::new();
        let mut folders = vec![String::new()];
        while let Some(folder) = folders.pop() {
            for item in fs::read_dir(self.output().join(&folder)).unwrap() {
                let item = item.unwrap();
                let path = format!("{folder}{}", item.file_name().to_str().unwrap());
                if item.file_type().unwrap().is_dir() {
                    folders.push(format!("{path}/"));
                    found.push(format!("{path}/"));
                } else {
                    found.push(path);
                }
            }
        }
        found.sort();
        found
    }
}

/// The path of each changed name with the path it was written to.
fn changed(report: &ExtractionReport) -> Vec<(&str, &str)> {
    let names = report.changed_names.iter();
    names.map(|name| (&*name.path, &*name.written)).collect()
}

/// Two files of one name, which no disk holds.
fn twice() -> Fixture {
    Fixture::new(&[
        Entry::file("docs/a.txt", b"one"),
        Entry::file("docs/a.txt", b"two"),
        Entry::file("other", b"three"),
    ])
}

const SECOND: &str = "docs/a (1).txt";

#[test]
fn a_taken_name_gets_a_number_and_stop_refuses_it() {
    for existing in [false, true] {
        let options = |choice| {
            let options = names(choice);
            if existing {
                into_existing(options)
            } else {
                options
            }
        };
        let fixture = twice();
        if existing {
            fs::create_dir(fixture.output()).unwrap();
        }
        for result in [
            fixture.preview_as(&options(NameChoice::Stop)).map(drop),
            fixture.extract_as(&options(NameChoice::Stop)).map(drop),
        ] {
            assert!(
                matches!(&result, Err(ArchiveError::PathCollision { path, entries })
                    if path == "docs/a.txt" && entries == &[0, 1]),
                "{result:?}"
            );
        }
        assert!(!fixture.output().join("docs").exists());

        let options = options(NameChoice::default());
        assert_eq!(fixture.preview_as(&options).unwrap().created, 4);
        let report = fixture.extract_as_previewed(&options);
        assert_eq!(
            report.changed_names,
            [ChangedName {
                entry_id: Some(1),
                path: "docs/a.txt".into(),
                written: SECOND.into(),
                directory: false,
                problem: NameProblem::Taken,
            }]
        );
        assert_eq!(report.kept_both, []);
        assert_eq!(fixture.read("docs/a.txt"), b"one");
        assert_eq!(fixture.read(SECOND), b"two");
        assert_eq!(fixture.read("other"), b"three");
    }
}

#[test]
fn what_windows_does_not_allow_becomes_an_underscore() {
    let _rules = test_rules::windows();
    for options in [
        ExtractionOptions::default(),
        into_existing(ExtractionOptions::default()),
    ] {
        let fixture = Fixture::new(&[
            // Made to collide with the names that the others get.
            Entry::file("a?.txt", b"1"),
            Entry::file("a_.txt", b"2"),
            Entry::file("a_ (1).txt", b"3"),
            Entry::file("A_.TXT", b"4"),
            Entry::file("a*.txt", b"5"),
            Entry::directory("dir. "),
            Entry::file("dir. /x", b"6"),
            Entry::file("dir. /aux.c", b"7"),
            Entry::file("COM\u{b9}", b"8"),
            Entry::file("CONIN$", b"9"),
            // An alternate stream of a file.
            Entry::file("notes.txt:hidden", b"10"),
            Entry::file("notes.txt", b"11"),
            // One name in two Unicode forms.
            Entry::file("caf\u{e9}", b"12"),
            Entry::file("cafe\u{301}", b"13"),
        ]);
        if options.placement == Placement::ExistingDirectory {
            fs::create_dir(fixture.output()).unwrap();
        }
        let report = fixture.extract_as_previewed(&options);
        assert_eq!(
            changed(&report),
            [
                ("a?.txt", "a_ (2).txt"),
                ("A_.TXT", "A_ (3).TXT"),
                ("a*.txt", "a_ (4).txt"),
                ("dir. ", "dir__"),
                ("dir. /aux.c", "dir__/aux_.c"),
                ("COM\u{b9}", "COM\u{b9}_"),
                ("CONIN$", "CONIN$_"),
                ("notes.txt:hidden", "notes.txt_hidden"),
                ("cafe\u{301}", "cafe\u{301} (1)"),
            ]
        );
        for (path, data) in [
            ("a_ (2).txt", "1"),
            ("a_.txt", "2"),
            ("a_ (1).txt", "3"),
            ("A_ (3).TXT", "4"),
            ("a_ (4).txt", "5"),
            ("dir__/x", "6"),
            ("dir__/aux_.c", "7"),
            ("COM\u{b9}_", "8"),
            ("CONIN$_", "9"),
            ("notes.txt_hidden", "10"),
            ("notes.txt", "11"),
            ("caf\u{e9}", "12"),
            ("cafe\u{301} (1)", "13"),
        ] {
            assert_eq!(fixture.read(path), data.as_bytes(), "{path}");
        }
        assert_eq!(fixture.tree().len(), 14);
    }
}

#[test]
fn equal_names_are_numbered_without_a_step_for_each_pair() {
    const COUNT: usize = 5_000;
    let entries: Vec<_> = (0..COUNT).map(|_| Entry::file("same.txt", b"x")).collect();
    let fixture = Fixture::new(&entries);
    fs::create_dir(fixture.output()).unwrap();
    // The numbers that are there already are passed once.
    for number in 1..=20 {
        fixture.mine(&format!("same ({number}).txt"));
    }
    let report = fixture.extract_as_previewed(&into_existing(ExtractionOptions::default()));
    assert_eq!(report.changed_names.len(), COUNT - 1);
    let written = |at: usize| &*report.changed_names[at].written;
    assert_eq!(written(0), format!("same ({COUNT}).txt"));
    assert_eq!(written(20), "same (21).txt");
    assert_eq!(fixture.tree().len(), COUNT + 20);
}

#[test]
fn spellings_that_differ_in_case_follow_the_disk() {
    let fixture = Fixture::new(&[
        Entry::file("net/xt_MARK.h", b"upper"),
        Entry::file("net/xt_mark.h", b"lower"),
        Entry::file("NET/other.h", b"other"),
    ]);
    fs::write(fixture.0.join("Probe"), b"").unwrap();
    let folds = fixture.0.join("pROBE").exists();
    let result = fixture.extract_as(&names(NameChoice::Stop));
    if !folds {
        let report = result.unwrap();
        assert_eq!(report.changed_names, []);
        assert_eq!(fixture.read("net/xt_MARK.h"), b"upper");
        assert_eq!(fixture.read("net/xt_mark.h"), b"lower");
        assert_eq!(fixture.read("NET/other.h"), b"other");
        return;
    }
    assert!(
        matches!(result, Err(ArchiveError::PathCollision { .. })),
        "{result:?}"
    );
    let report = fixture.extract_as_previewed(&ExtractionOptions::default());
    assert_eq!(
        changed(&report),
        [("net/xt_mark.h", "net/xt_mark (1).h"), ("NET", "net")]
    );
    assert_eq!(report.changed_names[1].problem, NameProblem::SameFolder);
    assert_eq!(fixture.read("net/xt_MARK.h"), b"upper");
    assert_eq!(fixture.read("net/xt_mark (1).h"), b"lower");
    assert_eq!(fixture.read("net/other.h"), b"other");
}

#[test]
fn a_flat_extraction_numbers_equal_names() {
    let fixture = Fixture::new(&[
        Entry::directory("a/"),
        Entry::file("a/x.txt", b"one"),
        Entry::file("b/x.txt", b"two"),
    ]);
    for files in [ConflictChoice::Stop, ConflictChoice::KeepBoth] {
        let options = ExtractionOptions {
            flatten: true,
            files,
            ..ExtractionOptions::default()
        };
        let report = fixture.extract_as_previewed(&options);
        assert_eq!(fixture.read("x.txt"), b"one");
        assert_eq!(fixture.read("x (1).txt"), b"two");
        assert_eq!(changed(&report), [("b/x.txt", "x (1).txt")]);
        fs::remove_dir_all(fixture.output()).unwrap();
    }
    // Skip keeps the first, as before.
    let options = ExtractionOptions {
        flatten: true,
        files: ConflictChoice::Skip,
        ..ExtractionOptions::default()
    };
    let report = fixture.extract_as_previewed(&options);
    assert_eq!(fixture.tree(), ["x.txt"]);
    assert_eq!(report.changed_names, []);
}

#[test]
fn what_exists_under_a_new_name_is_never_touched() {
    let entries = [
        Entry::file("docs/a.txt", b"one"),
        Entry::file("docs/a.txt", b"two"),
        Entry::file("a", b"file"),
        Entry::file("a/x", b"in the folder"),
    ];
    for files in [
        ConflictChoice::Stop,
        ConflictChoice::Replace,
        ConflictChoice::KeepNewer,
        ConflictChoice::KeepBoth,
    ] {
        let fixture = Fixture::new(&entries);
        for path in [SECOND, "docs/a (2).txt", "a (1)/x"] {
            fixture.mine(path);
        }
        // Also when the choice is for the path itself.
        let options = into_existing(ExtractionOptions {
            files,
            choices: [
                (SECOND.into(), ConflictChoice::Replace),
                ("a (1)".into(), ConflictChoice::Merge),
            ]
            .into(),
            ..ExtractionOptions::default()
        });
        let report = fixture.extract_as_previewed(&options);
        assert_eq!(
            changed(&report),
            [("docs/a.txt", "docs/a (3).txt"), ("a", "a (2)")]
        );
        assert_eq!(report.replaced, []);
        assert_eq!(report.kept_both, []);
        for path in [SECOND, "docs/a (2).txt", "a (1)/x"] {
            assert_eq!(fixture.read(path), b"mine", "{files:?} {path}");
        }
        assert_eq!(fixture.read("docs/a (3).txt"), b"two");
        assert_eq!(fixture.read("a (2)/x"), b"in the folder");
    }
}

#[test]
fn skip_leaves_out_an_output_whose_new_name_exists() {
    let general = |files| ExtractionOptions {
        files,
        ..ExtractionOptions::default()
    };
    let for_path = ExtractionOptions {
        choices: [(SECOND.into(), ConflictChoice::Skip)].into(),
        ..general(ConflictChoice::Replace)
    };
    for options in [general(ConflictChoice::Skip), for_path] {
        let fixture = twice();
        fixture.mine(SECOND);
        let report = fixture.extract_as(&into_existing(options)).unwrap();
        assert_eq!(report.status, ExtractionStatus::Completed);
        assert_eq!(report.changed_names, []);
        assert_eq!(
            report.skipped,
            [SkippedOutput {
                entry_id: Some(1),
                path: SECOND.into(),
                reason: SkipReason::Chosen,
            }]
        );
        assert_eq!(fixture.read(SECOND), b"mine");
        assert_eq!(fixture.tree().len(), 4);
    }
}

/// The temporary folder of a test is on APFS, which refuses a character that
/// Unicode does not have.
#[cfg(target_os = "macos")]
#[test]
fn a_name_that_apfs_refuses_does_not_stop_the_extraction() {
    let fixture = Fixture::new(&[
        Entry::file("new\u{378}.txt", b"one"),
        Entry::file("dir\u{ffff}/\u{fffe}é\u{e000}", b"two"),
        Entry::file("new_.txt", b"three"),
    ]);
    let report = fixture.extract_as_previewed(&ExtractionOptions::default());
    assert_eq!(report.changed_names.len(), 3);
    assert_eq!(fixture.read("new_ (1).txt"), b"one");
    assert_eq!(fixture.read("dir_/_é\u{e000}"), b"two");
    assert_eq!(fixture.read("new_.txt"), b"three");
}

/// A dry run shows `q_ (1).txt` for the entry, so a choice can name that path
/// as well as `q_.txt`.
#[test]
fn a_choice_can_name_the_path_with_the_number_or_the_one_before() {
    let _rules = test_rules::windows();
    let extract = |choice: &str| {
        let fixture = Fixture::new(&[Entry::file("q?.txt", b"new"), Entry::file("other", b"x")]);
        fixture.mine("q_.txt");
        let options = into_existing(ExtractionOptions {
            files: ConflictChoice::Replace,
            choices: [(choice.to_owned(), ConflictChoice::Skip)].into(),
            ..ExtractionOptions::default()
        });
        let preview = fixture.preview_as(&options);
        let report = fixture.extract_as(&options);
        assert_eq!(fixture.read("q_.txt"), b"mine");
        (fixture, preview, report)
    };
    for choice in ["q_ (1).txt", "q_.txt"] {
        let (fixture, preview, report) = extract(choice);
        let report = report.unwrap();
        assert_eq!(report.status, ExtractionStatus::Completed);
        assert_eq!(report.changed_names, []);
        let action = &preview.unwrap().items[0].action;
        assert!(matches!(action, OutputAction::Skip { .. }), "{action:?}");
        assert_eq!(report.skipped.len(), 1);
        assert_eq!(fixture.tree(), ["other", "q_.txt"]);
    }
    let (fixture, preview, report) = extract("q_ (2).txt");
    assert!(preview.is_err() && report.is_err());
    assert_eq!(fixture.tree(), ["q_.txt"]);
}

#[test]
fn a_name_that_is_taken_while_the_extraction_runs_gets_the_next_number() {
    for existing in [false, true] {
        let fixture = twice();
        let options = if existing {
            fs::create_dir(fixture.output()).unwrap();
            into_existing(ExtractionOptions::default())
        } else {
            ExtractionOptions::default()
        };
        let report = fixture
            .extract_hooked(
                &options,
                Some(&|stage| {
                    if stage == TestStage::BeforeEntry(1) {
                        fixture.mine(SECOND);
                    }
                    Ok(())
                }),
            )
            .unwrap();
        assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
        assert_eq!(changed(&report), [("docs/a.txt", "docs/a (2).txt")]);
        assert_eq!(report.kept_both, []);
        assert_eq!(fixture.read(SECOND), b"mine");
        assert_eq!(fixture.read("docs/a (2).txt"), b"two");
    }

    // In a new folder also a name that fits, which nobody chose about.
    let fixture = twice();
    let taken = |options: &ExtractionOptions| {
        fixture.extract_hooked(
            options,
            Some(&|stage| {
                if stage == TestStage::BeforeEntry(2) {
                    fixture.mine("other");
                }
                Ok(())
            }),
        )
    };
    let report = taken(&ExtractionOptions::default()).unwrap();
    assert_eq!(
        changed(&report),
        [("docs/a.txt", SECOND), ("other", "other (1)")]
    );
    assert_eq!(fixture.read("other"), b"mine");
    assert_eq!(fixture.read("other (1)"), b"three");
}

#[test]
fn a_path_that_is_not_below_the_destination_is_refused_or_brought_there() {
    for name in ["../up", "/abs", "a//b", "C:/x"] {
        let fixture = Fixture::new(&[
            Entry::file(name, b"data"),
            Entry::file("same", b"one"),
            Entry::file("same", b"two"),
        ]);
        let options = names(NameChoice::Stop);
        for result in [
            fixture.extract_as(&options).map(drop),
            fixture.preview_as(&options).map(drop),
        ] {
            assert!(
                matches!(
                    result,
                    Err(ArchiveError::UnsafeEntryPath { entry_id: 0, .. })
                ),
                "{name}: {result:?}"
            );
        }
        assert!(!fixture.output().exists());
        let options = names(NameChoice::Change);
        let preview = fixture.preview_as(&options).unwrap();
        let report = fixture.extract_as(&options).unwrap();
        let left_out = u64::from(name == "../up");
        assert_eq!(report.left_out(), left_out, "{name}: {report:?}");
        assert_eq!(report.files_written, 3 - left_out, "{name}: {report:?}");
        assert_eq!(
            (preview.relative_paths, report.relative_paths),
            (1 - left_out, 1 - left_out)
        );
        assert_eq!(preview.warnings, report.warnings);
        assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 2);
    }
}

#[cfg(unix)]
#[test]
fn a_link_to_a_file_with_a_new_name_is_reported() {
    let long = "n".repeat(300);
    let link = |name, target| Entry {
        mode: 0o120777,
        ..Entry::file(name, target)
    };
    let target = format!("docs/{long}");
    let fixture = Fixture::new(&[
        Entry::file(&target, b"data"),
        link("to-long", target.as_bytes()),
        Entry::file("same", b"one"),
        Entry::file("same", b"two"),
        link("to-same", b"same"),
    ]);
    let report = fixture.extract_as(&ExtractionOptions::default()).unwrap();
    // The target keeps the archive's text. That name is too long to be a
    // link's target too, so only the other link is made.
    assert_eq!(
        fs::read_link(fixture.output().join("to-same")).unwrap(),
        Path::new("same")
    );
    assert_eq!(report.changed_names.len(), 2);
    assert_eq!(report.warnings.len(), 1, "{:?}", report.warnings);
}

#[cfg(unix)]
#[test]
fn a_link_into_a_folder_with_a_new_name_is_reported() {
    let link = Entry {
        mode: 0o120777,
        ..Entry::file("link", b"d/x")
    };
    let entries = [
        Entry::file("d", b"file"),
        Entry::file("d/x", b"in the folder"),
        link,
    ];
    let fixture = Fixture::new(&entries);
    let report = fixture.extract_as_previewed(&ExtractionOptions::default());
    assert_eq!(report.warnings.len(), 1, "{:?}", report.warnings);
    assert!(
        report.warnings[0].contains("d (1)/x"),
        "{:?}",
        report.warnings
    );
    // The name that the folder really gets.
    let fixture = Fixture::new(&entries);
    fixture.mine("d (1)/x");
    let options = into_existing(ExtractionOptions::default());
    let report = fixture.extract_as_previewed(&options);
    assert!(
        report.warnings[0].contains("d (2)/x"),
        "{:?}",
        report.warnings
    );
}

#[test]
fn an_output_that_is_left_out_needs_no_name() {
    for existing in [false, true] {
        // An empty folder.
        let fixture = Fixture::new(&[Entry::file("a", b"file"), Entry::directory("a/")]);
        let options = ExtractionOptions {
            skip_empty_folders: true,
            ..ExtractionOptions::default()
        };
        let options = if existing {
            fs::create_dir(fixture.output()).unwrap();
            into_existing(options)
        } else {
            options
        };
        let report = fixture.extract_as_previewed(&options);
        assert_eq!(report.changed_names, []);
        assert_eq!(fixture.tree(), ["a"]);
    }
    // In a folder that exists and is skipped.
    let fixture = twice();
    fs::create_dir_all(fixture.output().join("docs")).unwrap();
    let options = into_existing(ExtractionOptions {
        folders: ConflictChoice::Skip,
        ..ExtractionOptions::default()
    });
    let report = fixture.extract_as(&options).unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(report.changed_names, []);
    assert_eq!(fixture.tree(), ["docs/", "other"]);
}

#[test]
fn every_new_name_is_listed_also_in_a_folder_with_a_new_name() {
    let fixture = Fixture::new(&[
        Entry::file("a", b"file"),
        Entry::file("a/x", b"one"),
        Entry::file("a/x", b"two"),
    ]);
    let report = fixture.extract_as_previewed(&ExtractionOptions::default());
    assert_eq!(changed(&report), [("a", "a (1)"), ("a/x", "a (1)/x (1)")]);
    assert_eq!(fixture.read("a (1)/x"), b"one");
    assert_eq!(fixture.read("a (1)/x (1)"), b"two");
}

#[test]
fn keep_both_gives_the_names_of_the_preview() {
    let fixture = Fixture::new(&[
        Entry::file("b.txt", b"lower"),
        Entry::file("B.txt", b"upper"),
    ]);
    fs::create_dir(fixture.output()).unwrap();
    for name in ["b.txt", "B.txt"] {
        fs::write(fixture.output().join(name), b"mine").unwrap();
    }
    if fs::read_dir(fixture.output()).unwrap().count() == 1 {
        return; // The disk folds case.
    }
    let options = into_existing(ExtractionOptions {
        files: ConflictChoice::KeepBoth,
        ..ExtractionOptions::default()
    });
    let mut listed: Vec<_> = fixture
        .preview_as(&options)
        .unwrap()
        .items
        .into_iter()
        .filter_map(|item| match item.action {
            OutputAction::KeepBoth { written } => Some((item.path, written)),
            _ => None,
        })
        .collect();
    let mut written: Vec<_> = fixture
        .extract_as(&options)
        .unwrap()
        .kept_both
        .into_iter()
        .map(|output| (output.path, output.written))
        .collect();
    listed.sort();
    written.sort();
    assert_eq!(listed, written);
    assert_eq!(listed[0].1, keep_both_name("B.txt", 2, false));
}

#[test]
fn both_files_of_a_long_name_are_kept() {
    // As long as every system allows, and more bytes than Linux allows.
    let mut names = vec![format!("{}.txt", "n".repeat(251))];
    if cfg!(any(target_os = "macos", windows)) {
        names.push(format!("{}.txt", "ж".repeat(251)));
    }
    for name in names {
        let fixture = Fixture::new(&[Entry::file(&name, b"new")]);
        fs::create_dir(fixture.output()).unwrap();
        fs::write(fixture.output().join(&name), b"mine").unwrap();
        let options = into_existing(ExtractionOptions {
            files: ConflictChoice::KeepBoth,
            ..ExtractionOptions::default()
        });
        for _ in 0..2 {
            let preview = fixture.preview_as(&options).unwrap();
            let report = fixture.extract_as(&options).unwrap();
            assert_eq!(report.status, ExtractionStatus::Completed);
            let written = &report.kept_both[0].written;
            assert_eq!(
                preview.items[0].action,
                OutputAction::KeepBoth {
                    written: written.clone()
                }
            );
            assert!(written.ends_with(".txt"));
            assert_eq!(fixture.read(written), b"new");
        }
        assert_eq!(fixture.read(&name), b"mine");
        assert_eq!(fs::read_dir(fixture.output()).unwrap().count(), 3);
    }
}

#[test]
fn a_kept_apple_double_file_stays_with_its_file() {
    let member = crate::archive::apple_double::build([0; 32], &[], b"fork");
    let fixture = Fixture::new(&[
        Entry::file("a", b"file"),
        Entry::file("._a", &member),
        Entry::file("a/x", b"one"),
        Entry::file("a/._x", &member),
        Entry::file("a/x", b"two"),
    ]);
    let options = ExtractionOptions {
        apple_double: AppleDoubleChoice::Keep,
        ..ExtractionOptions::default()
    };
    fixture.extract_as_previewed(&options);
    // A member that two entries can own goes with neither.
    assert_eq!(fixture.read("a (1)/._x"), member);
    assert_eq!(fixture.read("._a"), member);

    // One whose file gets another name.
    let long = "ж".repeat(300);
    let fixture = Fixture::new(&[
        Entry::file(&format!("._{long}"), &member),
        Entry::file(&long, b"data"),
    ]);
    let report = fixture.extract_as_previewed(&options);
    let [file, companion] = &report.changed_names[..] else {
        panic!("{:?}", report.changed_names);
    };
    assert_eq!(fixture.read(&file.written), b"data");
    assert_eq!(fixture.read(&companion.written), member);
    assert_eq!(companion.problem, NameProblem::GoesWith);
    assert!(companion.written.starts_with("._ж"));
    let [outcome] = &report.apple_double[..] else {
        panic!("{:?}", report.apple_double);
    };
    assert_eq!(
        outcome.result,
        crate::archive::AppleDoubleResult::Kept {
            written: companion.written.clone()
        }
    );
}
