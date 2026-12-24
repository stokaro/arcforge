//! Outputs whose name in the archive cannot be used at the destination (#990).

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
        extract_archive_with(
            &self.snapshot(),
            &ExtractionSelection::All,
            &self.output(),
            options,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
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

    fn read(&self, path: &str) -> Vec<u8> {
        fs::read(self.output().join(path)).unwrap()
    }
}

/// Two files of one name, which no disk holds.
fn twice() -> Fixture {
    Fixture::new(&[
        Entry::file("docs/a.txt", b"one"),
        Entry::file("docs/a.txt", b"two"),
        Entry::file("other", b"three"),
    ])
}

fn second() -> String {
    format!("docs/{}", keep_both_name("a.txt", 2, false))
}

#[test]
fn a_changed_name_is_reviewed_first_and_written_only_when_accepted() {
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
        let expected = ChangedName {
            entry_id: Some(1),
            path: "docs/a.txt".into(),
            written: second(),
            directory: false,
            problem: NameProblem::Taken,
        };

        let preview = fixture.preview_as(&options(NameChoice::Stop)).unwrap();
        assert_eq!(preview.changed_names, std::slice::from_ref(&expected));
        assert_eq!(preview.blocked, 1);
        assert_eq!(preview.items.len(), 1);
        assert_eq!(preview.items[0].path, second());
        assert_eq!(
            preview.items[0].action,
            OutputAction::Blocked {
                reason: BlockReason::ChangedName
            }
        );
        let error = fixture.extract_as(&options(NameChoice::Stop)).unwrap_err();
        assert!(
            matches!(&error, ArchiveError::PathCollision { path, entries }
                if path == "docs/a.txt" && entries == &[0, 1]),
            "{error:?}"
        );
        assert!(!fixture.output().join("docs").exists());

        let preview = fixture.preview_as(&options(NameChoice::Change)).unwrap();
        assert_eq!(preview.blocked, 0);
        assert_eq!(preview.created, 4);
        let report = fixture.extract_as(&options(NameChoice::Change)).unwrap();
        assert_eq!(report.status, ExtractionStatus::Completed);
        assert_eq!(report.changed_names, [expected]);
        assert_eq!(fixture.read("docs/a.txt"), b"one");
        assert_eq!(fixture.read(&second()), b"two");
        assert_eq!(fixture.read("other"), b"three");
    }
}

#[test]
fn one_output_can_be_accepted_or_left_out() {
    let choose = |choice| ExtractionOptions {
        choices: [(second(), choice)].into(),
        ..names(NameChoice::Stop)
    };
    let fixture = twice();
    let accepted = choose(ConflictChoice::KeepBoth);
    assert_eq!(fixture.preview_as(&accepted).unwrap().blocked, 0);
    let report = fixture.extract_as(&accepted).unwrap();
    assert_eq!(report.changed_names.len(), 1);
    assert_eq!(fixture.read(&second()), b"two");

    let fixture = twice();
    let left_out = choose(ConflictChoice::Skip);
    let preview = fixture.preview_as(&left_out).unwrap();
    assert_eq!((preview.blocked, preview.total_bytes), (0, 8));
    let report = fixture.extract_as(&left_out).unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(report.changed_names, []);
    assert_eq!(
        report.skipped,
        [SkippedOutput {
            entry_id: Some(1),
            path: second(),
            reason: SkipReason::Chosen,
        }]
    );
    assert!(!fixture.output().join(second()).exists());
    assert_eq!(fixture.read("docs/a.txt"), b"one");

    // Stop for one path holds against the general choice.
    let stopped = ExtractionOptions {
        names: NameChoice::Change,
        ..choose(ConflictChoice::Stop)
    };
    let fixture = twice();
    assert_eq!(fixture.preview_as(&stopped).unwrap().blocked, 1);
    fixture.extract_as(&stopped).unwrap_err();
    assert!(!fixture.output().exists());
}

#[test]
fn a_folder_left_out_takes_its_files_and_empty_parents_with_it() {
    let fixture = Fixture::new(&[
        Entry::file("top/a", b"file"),
        Entry::file("top/a/b/c", b"below"),
        Entry::file("kept", b"kept"),
    ]);
    let folder = format!("top/{}", keep_both_name("a", 2, true));
    let options = ExtractionOptions {
        choices: [
            (folder.clone(), ConflictChoice::Skip),
            ("top/a".into(), ConflictChoice::Stop),
        ]
        .into(),
        ..names(NameChoice::Change)
    };
    let report = fixture.extract_as(&options).unwrap();
    assert_eq!(report.skipped[0].path, format!("{folder}/b/c"));
    assert_eq!(report.skipped[0].reason, SkipReason::InSkippedFolder);
    assert_eq!(fixture.read("top/a"), b"file");
    assert!(!fixture.output().join(&folder).exists());
    assert_eq!(report.entries_planned, 2);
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
        // Written as they are, without a choice.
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
    let report = fixture.extract_as(&names(NameChoice::Change)).unwrap();
    let lower = format!("net/{}", keep_both_name("xt_mark.h", 2, false));
    assert_eq!(fixture.read("net/xt_MARK.h"), b"upper");
    assert_eq!(fixture.read(&lower), b"lower");
    assert_eq!(fixture.read("net/other.h"), b"other");
    let changed = report.changed_names;
    assert_eq!(changed.len(), 2);
    assert_eq!(
        (&*changed[0].written, changed[0].directory),
        (&*lower, false)
    );
    assert_eq!(changed[1].problem, NameProblem::SameFolder);
    assert_eq!((&*changed[1].path, &*changed[1].written), ("NET", "net"));
}

#[test]
fn a_flat_extraction_numbers_equal_names_when_they_may_change() {
    let fixture = Fixture::new(&[
        Entry::directory("a/"),
        Entry::file("a/x.txt", b"one"),
        Entry::file("b/x.txt", b"two"),
    ]);
    let options = ExtractionOptions {
        flatten: true,
        ..names(NameChoice::Change)
    };
    let report = fixture.extract_as(&options).unwrap();
    let second = keep_both_name("x.txt", 2, false);
    assert_eq!(fixture.read("x.txt"), b"one");
    assert_eq!(fixture.read(&second), b"two");
    assert_eq!(report.changed_names.len(), 1);
    assert_eq!(report.changed_names[0].written, second);
}

#[test]
fn an_existing_file_with_the_new_name_needs_its_own_choice() {
    let fixture = twice();
    fs::create_dir_all(fixture.output().join("docs")).unwrap();
    fs::write(fixture.output().join(second()), b"mine").unwrap();
    let options = into_existing(names(NameChoice::Change));
    let preview = fixture.preview_as(&options).unwrap();
    assert_eq!(preview.blocked, 1);
    let blocked = preview
        .items
        .iter()
        .find(|item| matches!(item.action, OutputAction::Blocked { .. }))
        .unwrap();
    assert_eq!(blocked.path, second());
    assert_eq!(
        blocked.action,
        OutputAction::Blocked {
            reason: BlockReason::Exists
        }
    );
    let options = ExtractionOptions {
        files: ConflictChoice::KeepBoth,
        ..options
    };
    let report = fixture.extract_as(&options).unwrap();
    assert_eq!(fixture.read(&second()), b"mine");
    // The report has the path that the file really got.
    assert_eq!(report.changed_names[0].written, report.kept_both[0].written);
    assert_eq!(fixture.read(&report.changed_names[0].written), b"two");
}

#[test]
fn a_path_out_of_the_destination_is_refused_with_every_choice() {
    for name in ["../up", "/abs", "a//b", "C:/x"] {
        let fixture = Fixture::new(&[
            Entry::file(name, b"data"),
            Entry::file("same", b"one"),
            Entry::file("same", b"two"),
        ]);
        let options = names(NameChoice::Change);
        for result in [
            fixture.extract_as(&options).map(drop),
            fixture.preview_as(&options).map(drop),
            fixture.preview_as(&names(NameChoice::Stop)).map(drop),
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
    let report = fixture.extract_as(&names(NameChoice::Change)).unwrap();
    // The target keeps the archive's text. That name is too long to be a
    // link's target too, so only the other link is made.
    assert_eq!(
        fs::read_link(fixture.output().join("to-same")).unwrap(),
        Path::new("same")
    );
    assert_eq!(report.changed_names.len(), 2);
    assert_eq!(report.warnings.len(), 1, "{:?}", report.warnings);
}
