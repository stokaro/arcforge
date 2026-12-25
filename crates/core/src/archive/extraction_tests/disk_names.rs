//! Names that a disk already has for another item (#1059): FAT and NTFS find
//! `LongFileName.txt` as `LONGFI~1.TXT` too. A hard link or a folder that
//! listings leave out stands for such a second name here, and
//! `a_disk_with_short_names_loses_nothing` runs on a real one.

use super::placement::completed;
use super::*;

const LONG: &str = "LongFileName.txt";
const SHORT: &str = "LONGFI~1.TXT";
const NEXT: &str = "LONGFI~1 (1).TXT";
const EVERY: [ConflictChoice; 5] = [
    ConflictChoice::Stop,
    ConflictChoice::Skip,
    ConflictChoice::Replace,
    ConflictChoice::KeepBoth,
    ConflictChoice::KeepNewer,
];

fn existing(files: ConflictChoice) -> ExtractionOptions {
    ExtractionOptions {
        placement: Placement::ExistingDirectory,
        files,
        ..ExtractionOptions::default()
    }
}

fn changed(names: &[ChangedName]) -> Vec<(&str, &str)> {
    names
        .iter()
        .map(|name| (&*name.path, &*name.written))
        .collect()
}

impl Fixture {
    fn extract_into(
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

    fn review(&self, options: &ExtractionOptions) -> Result<ExtractionPreview, ArchiveError> {
        preview_extraction(
            &self.snapshot(),
            &ExtractionSelection::All,
            &self.output(),
            options,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
        )
    }

    fn data(&self, path: &str) -> Vec<u8> {
        fs::read(self.output().join(path)).unwrap()
    }

    /// The user's file with a long name and the second name that a disk gives
    /// it.
    fn with_long_file(self) -> Self {
        let output = self.output();
        fs::create_dir(&output).unwrap();
        fs::write(output.join(LONG), b"mine").unwrap();
        fs::hard_link(output.join(LONG), output.join(SHORT)).unwrap();
        self
    }
}

#[test]
fn an_entry_never_replaces_one_that_the_disk_also_has_under_its_name() {
    let _names = test_names::second(&[SHORT]);
    for whole_files in [false, true] {
        for files in EVERY {
            let fixture = Fixture::new(&[Entry::file(LONG, b"long"), Entry::file(SHORT, b"short")]);
            let output = fixture.output();
            fs::create_dir(&output).unwrap();
            let options = ExtractionOptions {
                whole_files,
                ..existing(files)
            };
            let second_name = |stage| {
                if stage == TestStage::BeforeEntry(1) {
                    fs::hard_link(output.join(LONG), output.join(SHORT))?;
                }
                Ok(())
            };
            let report = completed(fixture.extract_into(&options, Some(&second_name)).unwrap());
            assert_eq!(changed(&report.changed_names), [(SHORT, NEXT)], "{files:?}");
            assert_eq!(report.replaced, []);
            assert_eq!(report.kept_both, []);
            assert_eq!(report.skipped, []);
            assert_eq!(fixture.data(LONG), b"long", "{files:?}");
            assert_eq!(fixture.data(NEXT), b"short", "{files:?}");
        }
    }
}

#[test]
fn a_file_of_the_user_that_has_the_name_as_a_second_one_stays() {
    let _names = test_names::second(&[SHORT]);
    let entries = [Entry::file(SHORT, b"short")];
    for files in EVERY {
        let fixture = Fixture::new(&entries).with_long_file();
        let options = existing(files);
        let preview = fixture.review(&options).unwrap();
        assert_eq!(preview.blocked, 0, "{files:?}");
        let report = completed(fixture.extract_into(&options, None).unwrap());
        assert_eq!(report.changed_names, preview.changed_names);
        assert_eq!(report.replaced, []);
        assert_eq!(fixture.data(LONG), b"mine", "{files:?}");
        if files == ConflictChoice::Skip {
            assert_eq!(report.changed_names, []);
            assert_eq!(report.skipped.len(), 1);
            continue;
        }
        assert_eq!(changed(&report.changed_names), [(SHORT, NEXT)], "{files:?}");
        assert_eq!(report.changed_names[0].problem, NameProblem::Taken);
        assert_eq!(report.kept_both, []);
        assert_eq!(fixture.data(NEXT), b"short");
    }

    // Who wants the archive's names or nothing gets nothing.
    let fixture = Fixture::new(&entries).with_long_file();
    let options = ExtractionOptions {
        names: NameChoice::Stop,
        ..existing(ConflictChoice::Replace)
    };
    for refused in [
        fixture.review(&options).map(drop),
        fixture.extract_into(&options, None).map(drop),
    ] {
        assert!(
            matches!(&refused, Err(ArchiveError::UnsafeEntryPath { entry_id: 0, reason })
                if reason.contains(SHORT)),
            "{refused:?}"
        );
    }
    assert_eq!(fixture.data(LONG), b"mine");
}

#[test]
fn an_item_with_the_name_itself_is_still_replaced_or_merged() {
    let _names = test_names::second(&["another"]);
    let fixture = Fixture::new(&[
        Entry::file(SHORT, b"short"),
        Entry::file("LONGFO~1/a", b"new"),
        Entry::file("ReadMe", b"new"),
    ]);
    let output = fixture.output();
    fs::create_dir_all(output.join("LONGFO~1")).unwrap();
    for path in [SHORT, "LONGFO~1/a", "ReadMe"] {
        fs::write(output.join(path), b"old").unwrap();
    }
    let options = existing(ConflictChoice::Replace);
    let report = completed(fixture.extract_into(&options, None).unwrap());
    assert_eq!(report.changed_names, []);
    assert_eq!(report.replaced.len(), 3);
    assert_eq!(fixture.data("LONGFO~1/a"), b"new");
}

#[test]
fn a_folder_that_has_the_name_as_a_second_one_is_not_written_into() {
    let _names = test_names::second(&["LONGFO~1"]);
    let fixture = Fixture::new(&[
        Entry::directory("LONGFO~1/"),
        Entry::file("LONGFO~1/a", b"new"),
    ]);
    let output = fixture.output();
    fs::create_dir_all(output.join("LONGFO~1")).unwrap();
    fs::write(output.join("LONGFO~1/a"), b"mine").unwrap();
    let options = existing(ConflictChoice::Replace);
    let preview = fixture.review(&options).unwrap();
    let report = completed(fixture.extract_into(&options, None).unwrap());
    assert_eq!(report.changed_names, preview.changed_names);
    assert_eq!(
        changed(&report.changed_names),
        [("LONGFO~1", "LONGFO~1 (1)")]
    );
    assert!(report.changed_names[0].directory);
    assert_eq!(report.directories_merged, 0);
    assert_eq!(fixture.data("LONGFO~1/a"), b"mine");
    assert_eq!(fixture.data("LONGFO~1 (1)/a"), b"new");
}

/// Two paths can also lead to one folder, for example where it is mounted
/// twice. The names are right then, but the file is one of this extraction.
#[test]
fn a_file_that_the_extraction_wrote_is_not_replaced_by_a_later_one() {
    for files in EVERY {
        let fixture = Fixture::new(&[
            Entry::file("first name", b"one"),
            Entry::file("second name", b"two"),
        ]);
        let output = fixture.output();
        fs::create_dir(&output).unwrap();
        let same_file = |stage| {
            if stage == TestStage::BeforeEntry(1) {
                fs::hard_link(output.join("first name"), output.join("second name"))?;
            }
            Ok(())
        };
        let report = fixture.extract_into(&existing(files), Some(&same_file));
        let report = completed(report.unwrap());
        assert_eq!(
            changed(&report.changed_names),
            [("second name", "second name (1)")],
            "{files:?}"
        );
        assert_eq!(fixture.data("first name"), b"one", "{files:?}");
        assert_eq!(fixture.data("second name (1)"), b"two", "{files:?}");
    }
}

#[test]
fn a_saved_entry_never_replaces_a_file_with_another_name() {
    let _names = test_names::second(&[SHORT]);
    let fixture = Fixture::new(&[Entry::file(SHORT, b"short")]).with_long_file();
    let refused = ChosenFile::after_panel(fixture.output().join(SHORT)).unwrap_err();
    assert!(
        matches!(&refused, ArchiveError::InvalidDestination(reason) if reason.contains(SHORT)),
        "{refused:?}"
    );
    ChosenFile::after_panel(fixture.output().join(LONG)).unwrap();
}

/// Set `ARCFORGE_SHORT_NAMES_TEST_DIR` to an empty folder on a FAT volume, or
/// on an NTFS volume that makes short names, and run the ignored tests.
#[test]
#[ignore = "needs ARCFORGE_SHORT_NAMES_TEST_DIR, a folder on a volume with short names"]
fn a_disk_with_short_names_loses_nothing() {
    let root = std::env::var_os("ARCFORGE_SHORT_NAMES_TEST_DIR")
        .map(PathBuf::from)
        .expect("ARCFORGE_SHORT_NAMES_TEST_DIR is set");
    let test = root.join("Names of a test");
    fs::create_dir(&test).unwrap();
    fs::write(test.join(LONG), b"probe").unwrap();
    assert_eq!(
        fs::read(test.join(SHORT)).unwrap(),
        b"probe",
        "the volume makes no short names"
    );
    let extract = |fixture: &Fixture, output: &Path, options: &ExtractionOptions| {
        let run = |output: &Path| {
            extract_impl(
                &fixture.snapshot(),
                &ExtractionSelection::All,
                output,
                options,
                &ExtractionLimits::default(),
                &CancellationToken::new(),
                &mut |_| {},
                None,
            )
        };
        completed(run(output).unwrap())
    };
    let both = Fixture::new(&[
        Entry::file(LONG, b"long"),
        Entry::file(SHORT, b"short"),
        Entry::file("LongFolderName/a", b"in long"),
        Entry::file("LONGFO~1/a", b"in short"),
    ]);
    let one = Fixture::new(&[
        Entry::file(SHORT, b"short"),
        Entry::file("LONGFO~1/a", b"new"),
    ]);
    let data = |folder: &Path, path: &str| fs::read(folder.join(path)).unwrap();
    for (at, files) in EVERY.into_iter().enumerate() {
        for new_folder in [false, true] {
            let output = test.join(format!("both {at} {new_folder}"));
            let options = if new_folder {
                ExtractionOptions {
                    files,
                    ..ExtractionOptions::default()
                }
            } else {
                fs::create_dir(&output).unwrap();
                existing(files)
            };
            let report = extract(&both, &output, &options);
            assert_eq!(
                changed(&report.changed_names),
                [(SHORT, NEXT), ("LONGFO~1", "LONGFO~1 (1)")],
                "{files:?}"
            );
            assert_eq!(report.replaced, []);
            for (path, expected) in [
                (LONG, "long"),
                (NEXT, "short"),
                ("LongFolderName/a", "in long"),
                ("LONGFO~1 (1)/a", "in short"),
            ] {
                assert_eq!(data(&output, path), expected.as_bytes(), "{files:?} {path}");
            }
        }

        let output = test.join(format!("mine {at}"));
        fs::create_dir_all(output.join("LongFolderName")).unwrap();
        for path in [LONG, "LongFolderName/a"] {
            fs::write(output.join(path), b"mine").unwrap();
        }
        let report = extract(&one, &output, &existing(files));
        assert_eq!(report.replaced, []);
        for path in [LONG, "LongFolderName/a"] {
            assert_eq!(data(&output, path), b"mine", "{files:?} {path}");
        }
        assert_eq!(data(&output, "LONGFO~1 (1)/a"), b"new");
        if files != ConflictChoice::Skip {
            assert_eq!(data(&output, NEXT), b"short");
        }
    }
    fs::remove_dir_all(&test).unwrap();
}

/// The user approved to replace the file that Finder named, not another one.
#[cfg(target_os = "macos")]
#[test]
fn a_reviewed_finder_replacement_does_not_take_a_second_name() {
    let fixture = Fixture::new(&[Entry::file(SHORT, b"archive")]);
    let long = fixture.0.join(LONG);
    let short = fixture.0.join(SHORT);
    fs::write(&long, b"mine").unwrap();
    fs::hard_link(&long, &short).unwrap();
    let review = || ReviewedPromiseReplacement::review(&fixture.snapshot(), &short);
    assert!(review().is_ok());
    let _names = test_names::second(&[SHORT]);
    assert!(matches!(review(), Err(ArchiveError::InvalidDestination(_))));
}
