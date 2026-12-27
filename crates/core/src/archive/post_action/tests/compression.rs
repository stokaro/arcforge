//! Inputs go only after their archive was compared with them.

use super::*;
use crate::archive::rar::RarWriteOptions;
use crate::archive::sevenz::SevenZipWriteOptions;
use crate::archive::stream::StreamFormat;
use crate::archive::tar::TarWriteOptions;
use crate::archive::{
    ArchiveEdits, CreateFormat, InputRequest, NO_STAGED_FILES, NewFolders, StagedFiles, UpdateMode,
    save_archive_copy,
};

#[test]
fn verified_inputs_go_to_the_trash_and_the_rest_follows() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let sources = folder.inputs();
    let before = census(&folder.at("in"));
    let plan = PostActionPlan {
        reveal: true,
        notify: true,
        ..trash_plan()
    };
    let mut actions = create(&folder, &host, &plan, &sources);
    assert_eq!(census(&folder.at("in")), before, "nothing ran yet");
    let report = run(&mut actions, &host);
    assert!(report.succeeded(), "{report:?}");
    assert!(census(&folder.at("in")).is_empty());
    assert_eq!(census(&folder.at("trash")), before);
    assert_eq!(*host.revealed.borrow(), [folder.at("out/new.zip")]);
    let notices = host.notices.borrow();
    assert_eq!(notices[0].title, "Archive created");
    assert_eq!(notices[0].body, "“new.zip” is ready.");
    assert_eq!(actions.retryable(), []);
    drop(notices);
    // A second run does nothing again.
    run(&mut actions, &host);
    assert_eq!(host.trashed.get(), 2);
    assert_eq!(host.notices.borrow().len(), 1);
}

#[test]
fn a_plan_without_a_source_action_moves_nothing() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let sources = folder.inputs();
    let before = census(&folder.at("in"));
    let plan = PostActionPlan {
        reveal: true,
        notify: true,
        ..PostActionPlan::default()
    };
    let report = run(&mut create(&folder, &host, &plan, &sources), &host);
    assert!(report.succeeded());
    assert!(report.step(PostActionStep::Sources).is_none());
    assert_eq!(host.trashed.get(), 0);
    assert_eq!(census(&folder.at("in")), before);
}

#[test]
fn every_format_can_be_compared_with_its_inputs() {
    let formats = [
        ("new.zip", CreateFormat::Zip, None),
        (
            "new.7z",
            CreateFormat::SevenZip(SevenZipWriteOptions::default()),
            None,
        ),
        (
            "new.tar",
            CreateFormat::Tar(TarWriteOptions::default()),
            None,
        ),
        (
            "new.rar",
            CreateFormat::Rar(RarWriteOptions::default()),
            Some("a secret"),
        ),
        (
            "set.part1.rar",
            CreateFormat::Rar(RarWriteOptions {
                volume_size: Some(100_000),
                ..RarWriteOptions::default()
            }),
            None,
        ),
    ];
    for (name, format, password) in formats {
        let folder = Folder::new();
        let host = FakeHost::new(&folder);
        let sources = folder.inputs();
        let before = census(&folder.at("in"));
        let options = CreateOptions {
            format,
            ..CreateOptions::default()
        };
        let mut actions = create_with(
            &folder,
            &host,
            &trash_plan(),
            &sources,
            name,
            &options,
            password,
        );
        let report = run(&mut actions, &host);
        assert!(report.succeeded(), "{name}: {report:?}");
        assert_eq!(census(&folder.at("trash")), before, "{name}");
    }
}

#[test]
fn a_compressed_file_is_compared_whatever_name_it_stores() {
    for format in StreamFormat::ALL {
        let Some(create) = CreateFormat::stream(format) else {
            continue;
        };
        let folder = Folder::new();
        let host = FakeHost::new(&folder);
        let source = folder.write("in/read me.txt", &bytes(50_000));
        let before = census(&folder.at("in"));
        let options = CreateOptions {
            format: create,
            ..CreateOptions::default()
        };
        let name = format!("other.{}", format.extension());
        let mut actions = create_with(
            &folder,
            &host,
            &trash_plan(),
            &[source],
            &name,
            &options,
            None,
        );
        let report = run(&mut actions, &host);
        assert!(report.succeeded(), "{name}: {report:?}");
        assert_eq!(census(&folder.at("trash")), before, "{name}");
    }
}

#[test]
fn a_damaged_archive_keeps_every_input() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let sources = folder.inputs();
    let before = census(&folder.at("in"));
    let mut actions = create(&folder, &host, &trash_plan(), &sources);
    // The whole file, so that the data of some entry is hit for certain.
    change_silently(&folder.at("out/new.zip"));
    let report = run(&mut actions, &host);
    for source in &sources {
        let (reason, detail) = kept(&report, source);
        assert_eq!(reason, KeptReason::NotVerified, "{detail}");
    }
    assert_eq!(host.trashed.get(), 0);
    assert_eq!(census(&folder.at("in")), before);
    assert!(!report.succeeded());
    assert_eq!(actions.retryable(), [PostActionStep::Sources]);
}

#[test]
fn an_archive_that_is_gone_or_replaced_keeps_every_input() {
    for (name, format) in every_format() {
        for gone in [true, false] {
            let folder = Folder::new();
            let host = FakeHost::new(&folder);
            let sources = inputs_of(&folder, &format);
            let before = census(&folder.at("in"));
            let options = CreateOptions {
                format,
                ..CreateOptions::default()
            };
            let plan = trash_plan();
            let mut actions = create_with(&folder, &host, &plan, &sources, &name, &options, None);
            let archive = folder.at("out").join(&name);
            if gone {
                fs::remove_file(&archive).unwrap();
            } else {
                replace(&archive);
            }
            let report = run(&mut actions, &host);
            for source in &sources {
                assert_eq!(kept(&report, source).0, KeptReason::NotVerified, "{name}");
            }
            assert_eq!(census(&folder.at("in")), before, "{name}");
        }
    }
}

#[test]
fn an_input_whose_content_differs_from_the_archive_is_kept() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let sources = folder.inputs();
    let mut actions = create(&folder, &host, &trash_plan(), &sources);
    // Same file, size and time: only the comparison can find it.
    change_silently(&folder.at("in/Project/big.bin"));
    let before = census(&folder.at("in/Project"));
    let report = run(&mut actions, &host);
    let (reason, detail) = kept(&report, &sources[0]);
    assert_eq!(reason, KeptReason::NotVerified);
    assert!(detail.contains("big.bin"), "{detail}");
    assert_eq!(census(&folder.at("in/Project")), before);
    // The other input is not affected.
    assert!(folder.at("trash/letter.txt").exists());
}

#[test]
fn a_replaced_or_changed_input_is_kept_and_the_others_go() {
    for how in ["replaced", "longer", "folder", "link", "gone"] {
        let folder = Folder::new();
        let host = FakeHost::new(&folder);
        let sources = folder.inputs();
        let project = census(&folder.at("in/Project"));
        let mut actions = create(&folder, &host, &trash_plan(), &sources);
        let letter = folder.at("in/letter.txt");
        match how {
            "replaced" => replace(&letter),
            "longer" => fs::write(&letter, b"a longer letter").unwrap(),
            "folder" => {
                fs::remove_file(&letter).unwrap();
                fs::create_dir(&letter).unwrap();
            }
            "link" => {
                #[cfg(unix)]
                {
                    fs::rename(&letter, folder.at("elsewhere")).unwrap();
                    std::os::unix::fs::symlink(folder.at("elsewhere"), &letter).unwrap();
                }
                #[cfg(not(unix))]
                continue;
            }
            _ => fs::remove_file(&letter).unwrap(),
        }
        let before = census(&folder.0.join("in"));
        let report = run(&mut actions, &host);
        let (reason, detail) = kept(&report, &letter);
        assert_eq!(reason, KeptReason::Changed, "{how}: {detail}");
        assert_eq!(census(&folder.at("trash/Project")), project, "{how}");
        let mut left = before;
        left.retain(|path, _| !path.starts_with("Project"));
        assert_eq!(census(&folder.at("in")), left, "{how}");
    }
}

#[test]
fn an_input_replaced_at_the_last_moment_is_kept() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let letter = folder.write("in/letter.txt", b"a letter");
    let mut actions = create(&folder, &host, &trash_plan(), std::slice::from_ref(&letter));
    // After the comparison, before the check that comes right before the
    // action.
    let at = letter.clone();
    let report = actions
        .run(&host, &CancellationToken::new(), &mut |progress| {
            if matches!(progress.work, PostActionWork::Moving { .. }) {
                replace(&at);
            }
        })
        .clone();
    assert_eq!(kept(&report, &letter).0, KeptReason::Changed);
    assert_eq!(host.trashed.get(), 0);
    assert_eq!(fs::read(&letter).unwrap(), b"a letter");
}

#[test]
fn another_file_that_went_to_the_trash_comes_back() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let letter = folder.write("in/letter.txt", b"a letter");
    let mut actions = create(&folder, &host, &trash_plan(), std::slice::from_ref(&letter));
    // While the system moves it: no check before can see this one.
    *host.before_trash.borrow_mut() = Some(Box::new(|path| {
        fs::rename(path, path.with_file_name("moved away")).unwrap();
        fs::write(path, b"somebody else's").unwrap();
    }));
    let report = run(&mut actions, &host);
    assert_eq!(kept(&report, &letter).0, KeptReason::Changed);
    assert_eq!(fs::read(&letter).unwrap(), b"somebody else's");
    assert!(census(&folder.at("trash")).is_empty());
}

#[test]
fn a_folder_with_something_the_archive_lacks_is_kept() {
    for what in ["new file", "new folder", "link", "removed"] {
        let folder = Folder::new();
        let host = FakeHost::new(&folder);
        let sources = folder.inputs();
        if what == "link" {
            #[cfg(unix)]
            std::os::unix::fs::symlink("notes.txt", folder.at("in/Project/link")).unwrap();
            #[cfg(not(unix))]
            continue;
        }
        let mut actions = create(&folder, &host, &trash_plan(), &sources);
        match what {
            "new file" => drop(folder.write("in/Project/Sources/later.txt", b"later")),
            "new folder" => fs::create_dir(folder.at("in/Project/later")).unwrap(),
            "removed" => fs::remove_file(folder.at("in/Project/notes.txt")).unwrap(),
            _ => {}
        }
        let before = census(&folder.at("in/Project"));
        let report = run(&mut actions, &host);
        let (reason, detail) = kept(&report, &sources[0]);
        let expected = if what == "removed" {
            KeptReason::Changed
        } else {
            KeptReason::Incomplete
        };
        assert_eq!(reason, expected, "{what}: {detail}");
        assert_eq!(census(&folder.at("in/Project")), before, "{what}");
        assert!(folder.at("trash/letter.txt").exists(), "{what}");
    }
}

#[test]
fn an_update_keeps_what_it_did_not_write() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let sources = folder.inputs();
    let original = folder.at("out/old.zip");
    write_archive(
        &plan_inputs(&[folder.at("in/letter.txt")]),
        &original,
        &CreateOptions::default(),
        None,
    );
    let snapshot = open(&original);
    let (mut removed, mut files, mut folders) = (
        std::collections::BTreeSet::new(),
        StagedFiles::default(),
        NewFolders::new(),
    );
    let (renamed, utf8) = (Default::default(), Default::default());
    let unchanged = ArchiveEdits {
        removed: &removed.clone(),
        renamed: &renamed,
        utf8: &utf8,
        archive_comment: None,
        new_folders: &folders.clone(),
        files: &NO_STAGED_FILES,
    };
    let cancel = CancellationToken::new();
    let plan = crate::archive::plan_inputs(
        &snapshot,
        unchanged,
        &InputRequest {
            sources: &sources,
            destination: "",
            mode: UpdateMode::UpdateNewer,
            filter: None,
        },
        &InputLimits::default(),
        &cancel,
    )
    .unwrap();
    let saved_to = folder.at("out/new.zip");
    let prepared = PreparedPostActions::for_inputs(
        &trash_plan(),
        PostActionOperation::Update,
        &sources,
        std::slice::from_ref(&saved_to),
        &saved_to,
        &host,
    )
    .unwrap();
    plan.stage(&mut removed, &mut files, &mut folders);
    let saved = save_archive_copy(
        &snapshot,
        ArchiveEdits {
            removed: &removed,
            renamed: &renamed,
            utf8: &utf8,
            archive_comment: None,
            new_folders: &folders,
            files: &files,
        },
        &saved_to,
        &StreamLimits::user_started(),
        &cancel,
    )
    .unwrap();
    let before = census(&folder.at("in/Project"));
    let mut actions = prepared.after_writing(vec![WrittenArchive::new(
        saved.snapshot,
        ArchivedInputs::new(&plan).unwrap(),
    )]);
    let report = run(&mut actions, &host);
    let (reason, detail) = kept(&report, &sources[1]);
    assert_eq!(reason, KeptReason::Incomplete, "{detail}");
    assert_eq!(fs::read(&sources[1]).unwrap(), b"a letter");
    assert_eq!(census(&folder.at("trash/Project")), before);
}

#[test]
fn an_operation_without_a_result_runs_nothing() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let sources = folder.inputs();
    let before = census(&folder.at("in"));
    let archive = folder.at("out/new.zip");
    let mut actions = PreparedPostActions::for_inputs(
        &PostActionPlan {
            notify: true,
            ..trash_plan()
        },
        PostActionOperation::Create,
        &sources,
        std::slice::from_ref(&archive),
        &archive,
        &host,
    )
    .unwrap()
    .without_result("no archive was written");
    let report = run(&mut actions, &host);
    for step in &report.steps {
        let StepOutcome::NotRun { reason } = &step.outcome else {
            panic!("{step:?}");
        };
        assert_eq!(reason, "no archive was written");
    }
    assert_eq!(actions.retryable(), []);
    assert_eq!(census(&folder.at("in")), before);
    assert!(host.notices.borrow().is_empty());
}

#[test]
fn a_stop_while_the_permission_is_asked_for_is_no_failure() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let plan = PostActionPlan {
        notify: true,
        ..PostActionPlan::default()
    };
    let mut actions = create(&folder, &host, &plan, &folder.inputs());
    host.unanswered.set(true);
    let report = run(&mut actions, &host);
    assert_eq!(report.steps[0].outcome, StepOutcome::Cancelled);
    // It can be shown later.
    host.unanswered.set(false);
    assert!(retry(&mut actions, PostActionStep::Notify, &host).succeeded());
}

#[test]
fn separate_archives_are_each_compared_with_their_own_input() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let sources = folder.inputs();
    let archives = [folder.at("out/a.zip"), folder.at("out/b.zip")];
    let prepared = PreparedPostActions::for_inputs(
        &PostActionPlan {
            notify: true,
            ..trash_plan()
        },
        PostActionOperation::Create,
        &sources,
        &archives,
        &folder.at("out"),
        &host,
    )
    .unwrap();
    let written = sources
        .iter()
        .zip(&archives)
        .map(|(source, archive)| {
            let inputs = plan_inputs(std::slice::from_ref(source));
            write_archive(&inputs, archive, &CreateOptions::default(), None);
            WrittenArchive::open(
                archive,
                ArchivedInputs::new(inputs.preview()).unwrap(),
                &CancellationToken::new(),
            )
        })
        .collect();
    let mut actions = prepared.after_writing(written);
    change_silently(&archives[0]);
    let before = census(&folder.at("in/Project"));
    let report = run(&mut actions, &host);
    assert_eq!(kept(&report, &sources[0]).0, KeptReason::NotVerified);
    assert_eq!(census(&folder.at("in/Project")), before);
    assert!(folder.at("trash/letter.txt").exists());
    assert_eq!(
        host.notices.borrow()[0].body,
        "2 archives are ready, but one action after it was not done."
    );
    // A program cannot get two archives in place of one.
    let one = PostActionPlan {
        programs: vec![ProgramAction {
            arguments: vec![ProgramArgument::Placeholder(Placeholder::Archive)],
            ..ProgramAction::new(std::env::current_exe().unwrap())
        }],
        ..PostActionPlan::default()
    };
    let refused = PreparedPostActions::for_inputs(
        &one,
        PostActionOperation::Create,
        &sources,
        &archives,
        &folder.at("out"),
        &host,
    );
    assert!(matches!(refused, Err(PlanError::Invalid { .. })));
}

#[test]
fn a_refused_trash_keeps_the_inputs_and_a_retry_moves_only_the_rest() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let sources = folder.inputs();
    let letter = fs::read(&sources[1]).unwrap();
    let mut actions = create(&folder, &host, &trash_plan(), &sources);
    host.refuse_after.set(Some(1));
    let report = run(&mut actions, &host);
    let (reason, detail) = kept(&report, &sources[1]);
    assert_eq!(reason, KeptReason::Refused);
    assert_eq!(detail, "the Trash cannot be opened");
    assert_eq!(fs::read(&sources[1]).unwrap(), letter);
    assert!(folder.at("trash/Project").exists());
    assert_eq!(report.steps[0].attempts, 1);
    assert!(folder.at("out/new.zip").exists(), "the archive stays");

    host.refuse_after.set(None);
    let report = retry(&mut actions, PostActionStep::Sources, &host);
    assert!(report.succeeded(), "{report:?}");
    assert_eq!(report.steps[0].attempts, 2);
    assert_eq!(host.trashed.get(), 2, "the first one was not moved again");
    assert!(census(&folder.at("in")).is_empty());
}

#[test]
fn a_trash_that_only_claims_success_is_not_believed() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let sources = folder.inputs();
    let before = census(&folder.at("in"));
    let mut actions = create(&folder, &host, &trash_plan(), &sources);
    host.lie.set(true);
    let report = run(&mut actions, &host);
    for source in &sources {
        assert_eq!(kept(&report, source).0, KeptReason::Refused);
    }
    assert_eq!(census(&folder.at("in")), before);
}

/// Cancel at each event in turn: no source is ever lost, whatever the
/// stage, and a later retry ends the work.
#[test]
fn a_cancel_at_any_stage_loses_nothing() {
    let mut stage = 0;
    loop {
        let folder = Folder::new();
        let host = FakeHost::new(&folder);
        let sources = folder.inputs();
        let before = census(&folder.at("in"));
        let mut actions = create(&folder, &host, &trash_plan(), &sources);
        let cancel = CancellationToken::new();
        let mut seen = 0;
        if stage == 0 {
            cancel.cancel();
        }
        let report = actions
            .run(&host, &cancel, &mut |_| {
                seen += 1;
                if seen == stage {
                    cancel.cancel();
                }
            })
            .clone();
        let mut found = census(&folder.at("in"));
        found.extend(census(&folder.at("trash")));
        assert_eq!(found, before, "stage {stage}");
        if !cancel.is_cancelled() {
            assert!(report.succeeded());
            break;
        }
        for source in report.kept_sources() {
            assert!(source.path.exists(), "stage {stage}");
        }
        if !report.succeeded() {
            let report = run(&mut actions, &host);
            assert!(report.succeeded(), "stage {stage}: {report:?}");
        }
        assert!(census(&folder.at("in")).is_empty());
        stage += 1;
    }
    assert!(stage > 8, "the run reports its stages");
}

#[test]
fn a_plan_that_would_move_the_archive_or_cannot_work_is_refused_before() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let sources = folder.inputs();
    let prepare = |plan: &PostActionPlan, archive: &Path| {
        PreparedPostActions::for_inputs(
            plan,
            PostActionOperation::Create,
            &sources,
            &[archive.to_owned()],
            archive,
            &host,
        )
        .map(drop)
    };
    let outside = folder.at("out/new.zip");
    assert_eq!(prepare(&trash_plan(), &outside), Ok(()));
    let refused = |plan: &PostActionPlan, archive: &Path, why: &str| {
        let error = prepare(plan, archive).unwrap_err().to_string();
        assert!(error.contains(why), "{error}");
    };
    refused(
        &trash_plan(),
        &folder.at("in/Project/new.zip"),
        "which the plan moves",
    );
    refused(&trash_plan(), &sources[1], "which the plan moves");
    refused(
        &move_plan(&folder.at("in/Project/Sources")),
        &outside,
        "into itself",
    );
    refused(&move_plan(&folder.at("in")), &outside, "already");
    refused(
        &move_plan(&folder.at("missing")),
        &outside,
        "cannot be used",
    );
    refused(&move_plan(&sources[1]), &outside, "not a folder");
    for (feature, why) in [
        (HostFeature::Trash, "nothing can be moved to"),
        (HostFeature::Reveal, "cannot be shown"),
        (HostFeature::Notify, "a notification"),
    ] {
        host.missing.set(Some(feature));
        let plan = PostActionPlan {
            reveal: true,
            notify: true,
            ..trash_plan()
        };
        refused(&plan, &outside, why);
    }
}

#[test]
fn inputs_inside_another_input_go_with_it() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let mut sources = folder.inputs();
    sources.push(folder.at("in/Project/notes.txt"));
    let before = census(&folder.at("in"));
    let report = run(&mut create(&folder, &host, &trash_plan(), &sources), &host);
    assert!(report.succeeded(), "{report:?}");
    assert_eq!(report.steps[0].sources.len(), 2);
    assert_eq!(census(&folder.at("trash")), before);
}

/// The archive has a file that changed after the review as it was read. Its
/// source stays, because nobody looked at that version (#1154).
#[test]
fn an_input_that_changed_before_it_was_packed_is_kept() {
    for (name, format) in every_format() {
        let folder = Folder::new();
        let host = FakeHost::new(&folder);
        let sources = inputs_of(&folder, &format);
        let letter = folder.at("in/letter.txt");
        let archive = folder.at("out").join(&name);
        let prepared = PreparedPostActions::for_inputs(
            &trash_plan(),
            PostActionOperation::Create,
            &sources,
            std::slice::from_ref(&archive),
            &archive,
            &host,
        )
        .unwrap();
        let inputs = plan_inputs(&sources);
        fs::write(&letter, b"another letter, written after the review").unwrap();
        let options = CreateOptions {
            format,
            ..CreateOptions::default()
        };
        let created = write_archive(&inputs, &archive, &options, None);
        assert_eq!(created.report.changed().count(), 1, "{name}");
        let mut actions = prepared.after_writing(vec![WrittenArchive::new(
            created.snapshot,
            ArchivedInputs::new(inputs.preview()).unwrap(),
        )]);
        let report = run(&mut actions, &host);
        assert_eq!(kept(&report, &letter).0, KeptReason::Changed, "{name}");
        assert!(letter.exists(), "{name}");
        // Its neighbors are not affected.
        assert_eq!(
            folder.at("trash/Project").exists(),
            sources.len() > 1,
            "{name}"
        );
    }
}
