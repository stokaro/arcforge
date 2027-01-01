use super::*;
use arcforge_core::archive::{
    CancellationToken, StreamLimits, create_and_open_archive, create_archive_batch,
};

#[test]
fn macos_fixing_a_password_mismatch_does_not_require_a_format_change() {
    let mut window = Window::open(&["Alpine.tiff"]);
    let protect = |on| FormEvent::Toggle {
        row: key::PROTECT,
        on,
    };
    window.send(protect(true));
    window.send(FormEvent::Password {
        row: key::PASSWORD,
        entry: PasswordEntry::Differs,
    });
    let form = window.form();
    assert!(form.row(key::PASSWORD).is_some());
    assert!(!window.can_create());
    assert!(window.status().contains("not the same"));
    assert!(form.row(key::NO_PASSWORD).is_none());
    window.send(FormEvent::Password {
        row: key::PASSWORD,
        entry: same("synthetic fixture"),
    });
    assert!(window.can_create());

    window.kind("7z");
    window.choose(
        Step::Protection,
        key::PROTECT,
        "A password for the files and their names",
    );
    window.send(FormEvent::Detail(false));
    window.send(protect(false));
    assert!(!window.draft().protected());
    window.send(protect(true));
    assert!(window.draft().hide_names);
    assert!(
        !window.can_create(),
        "enabling protection needs a fresh password"
    );
    window.kind("ZIP");
    window.send(FormEvent::Detail(false));
    let form = window.form();
    assert!(
        form.row(key::NO_PASSWORD)
            .unwrap()
            .label
            .contains("cannot hide names")
    );
    assert!(!window.can_create());
}

#[test]
fn macos_save_preset_keeps_the_question_open_if_settings_are_read_only() {
    for newer in [true, false] {
        let mut window = Window::new();
        window.workspace.set_form_host(crate::FormHost::Modeless);
        window.start(&["Alpine.tiff"]);
        window.workspace.settings_from_newer_version = newer;
        window.workspace.settings_recovery =
            (!newer).then_some(crate::preferences::SettingsRecovery::Unreadable);
        window.press(Step::Save, key::SAVE_PRESET);
        window.send(FormEvent::Press {
            row: key::CONFIRM_PRESET,
        });
        window.settle();
        let form = window.form();
        assert!(form.row(key::PRESET_NAME).is_some());
        assert!(form.row(key::PROBLEM).unwrap().label.contains("read-only"));
        assert!(window.workspace.presets.items().is_empty());
        window.send(FormEvent::Press {
            row: key::CANCEL_PRESET,
        });
        assert!(window.can_create());
    }
}

#[test]
fn macos_save_preset_is_a_separate_question_in_the_archive_draft() {
    use arcforge_core::archive::preset::{DestinationPolicy, Preset};
    use arcforge_form::FormEvent::{Edit, Press, Toggle};
    let mut window = Window::new();
    window.workspace.set_form_host(crate::FormHost::Modeless);
    window.start(&["Alpine.tiff", "Blue.tiff"]);
    window.choose(Step::Protection, key::PROTECT, "A password for the files");
    window.password(same("synthetic fixture"));
    window.choose(Step::Parts, key::PARTS, "Several parts");
    let before = window.draft().parts;
    let folder = window.folder.path().to_path_buf();
    window
        .workspace
        .creation_folder_picked(Some(folder.clone()));
    window.settle();
    window.press(Step::Save, key::SAVE_PRESET);
    let form = window.form();
    let question = form.assistant.as_ref().unwrap();
    assert!(!form.accepts_files());
    assert_eq!(question.finish, "Save Preset");
    assert_eq!(form.brief().unwrap().focus, key::PRESET_NAME);
    let (save, cancel) = question.question.unwrap();
    assert_eq!(question.enter, Some((key::PRESET_NAME, save)));
    assert_eq!(form.pages.len(), 1);
    assert!(matches!(
        form.row(key::INCLUDE_FOLDER).unwrap().control,
        Control::Toggle(false)
    ));
    let edit = || Edit {
        row: key::PRESET_NAME,
        text: "Print Delivery".into(),
    };
    window.send(edit());
    window.send(Toggle {
        row: key::INCLUDE_FOLDER,
        on: true,
    });
    window.send(FormEvent::Finish);
    window.send(Press { row: cancel });
    window.send(edit());
    window.send(Press { row: save });
    window.settle();
    assert_eq!(window.form().page, window.page_of(Step::Save));
    assert!(window.form().accepts_files());
    assert!(window.form().row(key::PRESET_NAME).is_none());
    assert!(window.workspace.presets.items().is_empty());
    assert_eq!(window.draft().parts, before);
    assert!(window.can_create());
    for (name, include) in [("Print Delivery", false), ("At Home", true)] {
        window.press(Step::Save, key::SAVE_PRESET);
        assert!(matches!(
            window.form().row(key::INCLUDE_FOLDER).unwrap().control,
            Control::Toggle(false)
        ));
        window.send(Edit {
            row: key::PRESET_NAME,
            text: name.into(),
        });
        if include {
            window.send(Toggle {
                row: key::INCLUDE_FOLDER,
                on: true,
            });
        }
        window.send(Press { row: save });
        window.send(Press { row: save });
        window.settle();
        let saved = window.workspace.presets.named(name).unwrap();
        let Ok(Preset::Create(values)) = &saved.value else {
            panic!("missing creation preset")
        };
        assert_eq!(
            values.destination,
            include.then(|| DestinationPolicy::Folder(folder.clone()))
        );
        assert_eq!(values.password, Some(PasswordPolicy::Ask));
        assert!(values.volume_size.is_some());
        assert!(window.can_create());
        assert_eq!(window.form().page, window.page_of(Step::Save));
        assert!(window.form().row(key::PRESET_NAME).is_none());
    }
    assert_eq!(window.workspace.presets.items().len(), 2);
    let confirmation = "Saved as “At Home”.";
    assert_eq!(window.row(Step::Save, key::SAVE_PRESET).label, confirmation);
    window.send(FormEvent::Detail(false));
    assert_eq!(window.row(Step::Save, key::SAVE_PRESET).label, confirmation);
    window.choose(Step::Purpose, key::PURPOSE, "A backup that can be repaired");
    assert_eq!(
        window.row(Step::Save, key::SAVE_PRESET).label,
        "Keep these choices for other archives"
    );
    assert_eq!(std::fs::read_dir(folder).unwrap().count(), 2);
}

pub(super) fn parts(each: bool, desktop: Arc<Shows>) -> Window {
    let mut window = Window::new();
    window.workspace.set_desktop(desktop);
    window.write("photo.raw", &[42; 100_000]);
    window.write("notes.txt", b"meeting");
    window
        .workspace
        .dispatch_command(WorkspaceCommand::NewArchive, &window.context);
    window.send(FormEvent::Files(
        ["photo.raw", "notes.txt"]
            .map(|file| window.path(file))
            .to_vec(),
    ));
    window.settle();
    if each {
        window.toggle(Step::Save, key::EACH, true);
    }
    window.choose(Step::Compression, key::LEVEL, "No compression");
    window.choose(Step::Parts, key::PARTS, "Several parts");
    window.settle();
    window.choose(Step::Parts, key::PART_SIZE, "Another size");
    window.text(Step::Parts, key::OWN_SIZE, "64 KiB");
    if each {
        window.choose(Step::Parts, key::CUT, "Numbered files (.zip.001)");
    }
    window
}

fn check_selection(window: &mut Window, desktop: &Shows, expected: &[PathBuf]) {
    let asked = window.asked().last().cloned().unwrap();
    assert!(
        asked.labels.iter().any(|label| label == "Show in Finder"),
        "{asked:?}"
    );
    window.answer("Show in Finder");
    assert!(window.workspace.new_archive.is_none());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while desktop.0.lock().unwrap().is_empty() {
        assert!(
            std::time::Instant::now() < deadline,
            "Finder did not receive any files"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let mut expected = expected.to_vec();
    expected.sort();
    let mut selected = desktop.0.lock().unwrap().clone();
    selected.sort();
    assert_eq!(selected, expected);
    assert!(selected.iter().all(|file| file.is_file()));
}

#[test]
fn mac_parts_and_save_name_even_a_single_numbered_piece() {
    let mut window = parts(false, Arc::new(Shows::default()));
    window.text(Step::Save, key::NAME, "Hill.zip");
    window.text(Step::Parts, key::OWN_SIZE, "1 MiB");
    for (kind, opening) in [
        ("Numbered files (.zip.001)", "Hill.zip.001"),
        ("Split ZIP (.z01, .z02, .zip)", "Hill.zip"),
    ] {
        window.choose(Step::Parts, key::CUT, kind);
        for text in [
            window.row(Step::Parts, key::PART_SIZE).detail,
            window.row(Step::Save, key::SUMMARY).label,
        ] {
            assert!(text.contains(&format!("Open “{opening}”")), "{text}");
            assert!(!text.contains(".002") && !text.contains(".z01"), "{text}");
        }
    }
}

#[test]
fn mac_parts_and_save_drop_a_previous_estimate_when_the_size_is_invalid() {
    let mut window = parts(false, Arc::new(Shows::default()));
    window.text(Step::Parts, key::OWN_SIZE, "150 apples");
    assert!(!window.can_create());
    let summary = window.row(Step::Save, key::SUMMARY).label;
    for stale in ["64 KiB", "Open “", "2 parts", ".z01"] {
        assert!(!summary.contains(stale), "{summary}");
    }
    window.text(Step::Parts, key::OWN_SIZE, "64 KiB");
    assert!(window.row(Step::Save, key::SUMMARY).label.contains(".z01"));
}

#[test]
fn mac_parts_and_save_identify_the_opening_file_and_follow_the_current_split() {
    let mut window = parts(false, Arc::new(Shows::default()));
    window.text(Step::Save, key::NAME, "Alpine prints.zip");
    let verify = |window: &mut Window, opening: &str, companion: &str| {
        let parts = window.row(Step::Parts, key::PART_SIZE).detail;
        let summary = window.row(Step::Save, key::SUMMARY).label;
        for text in [parts, summary] {
            assert!(text.contains(&format!("Open “{opening}”")), "{text}");
            assert!(
                text.contains(companion) && text.contains("2 parts"),
                "{text}"
            );
        }
    };
    verify(&mut window, "Alpine prints.zip", "Alpine prints.z01");
    window.choose(Step::Parts, key::CUT, "Numbered files (.zip.001)");
    verify(
        &mut window,
        "Alpine prints.zip.001",
        "Alpine prints.zip.002",
    );
    window.text(Step::Save, key::NAME, "Hill.zip");
    verify(&mut window, "Hill.zip.001", "Hill.zip.002");
    let summary = window.row(Step::Save, key::SUMMARY).label;
    assert!(
        !summary.contains("Alpine") && !summary.contains(".z01"),
        "{summary}"
    );
    window.choose(Step::Parts, key::PARTS, "One file");
    let summary = window.row(Step::Save, key::SUMMARY).label;
    assert!(
        !summary.contains("Open “") && !summary.contains(".001"),
        "{summary}"
    );
}

#[test]
fn a_split_zip_rechecks_the_whole_stem_before_publishing_and_opens_without_a_selection() {
    let mut window = parts(false, Arc::new(Shows::default()));
    window.text(Step::Save, key::NAME, "Alpine prints.zip");
    window.write("Alpine prints.z01", b"earlier part");
    window.write("Alpine prints (1).zip", b"another archive");
    // Command-Return from Parts must still lead back to the name after Escape.
    window.send(FormEvent::Page(window.page_of(Step::Parts)));
    window.create();
    let first = window.asked().last().cloned().unwrap();
    assert!(first.detail.contains("Alpine prints.z01"), "{first:?}");
    assert!(first.detail.contains("Alpine prints (2).zip"), "{first:?}");
    assert_eq!(first.labels, ["Use Free Name"]);
    window.answer("");
    assert_eq!(window.form().page, window.page_of(Step::Save));
    assert_eq!(
        window.creation().draft.name.as_deref(),
        Some("Alpine prints.zip")
    );
    assert!(!window.path("Alpine prints.zip").exists());
    window.create();
    window.write("Alpine prints (2).z01", b"arrived during the question");
    window.answer("Use Free Name");
    let second = window.asked().last().cloned().unwrap();
    assert!(
        second.detail.contains("Alpine prints (2).z01"),
        "{second:?}"
    );
    assert!(
        second.detail.contains("Alpine prints (3).zip"),
        "{second:?}"
    );
    assert!(!window.path("Alpine prints (2).zip").exists());
    window.answer("Use Free Name");
    assert_eq!(window.archive(), window.path("Alpine prints (3).zip"));
    assert!(window.path("Alpine prints (3).z01").is_file());
    assert_eq!(window.entries().len(), 2);
    assert_eq!(window.workspace.selected, None);
    assert_eq!(window.workspace.selection_count(), 0);
    let document = window.workspace.document.as_ref().unwrap();
    assert!(!document.edits.can_undo() && !document.edits.can_redo());
    assert_eq!(
        std::fs::read(window.path("Alpine prints.z01")).unwrap(),
        b"earlier part"
    );
    assert_eq!(
        std::fs::read(window.path("Alpine prints (1).zip")).unwrap(),
        b"another archive"
    );
    assert_eq!(
        std::fs::read(window.path("Alpine prints (2).z01")).unwrap(),
        b"arrived during the question"
    );
    assert_eq!(
        std::fs::read(window.path("photo.raw")).unwrap(),
        vec![42; 100_000]
    );
    assert_eq!(std::fs::read(window.path("notes.txt")).unwrap(), b"meeting");
}

#[test]
fn canceling_open_reveals_both_saved_parts_and_keeps_inputs() {
    let desktop = Arc::new(Shows::default());
    let mut window = parts(false, desktop.clone());
    let creation = window.workspace.new_archive.as_mut().unwrap();
    creation.draft.after.sources = SourceAction::Trash;
    let mut order = creation.order().unwrap();
    order.options.volumes = Some(VolumeOptions {
        kind: VolumeKind::Native,
        size: 65_536,
    });
    let CreationPlan::Combined(inputs) = &order.inputs else {
        panic!("one archive")
    };
    let folder = order.folder().to_owned();
    let path = folder.join("Field notes.zip");
    let cancel = CancellationToken::new();
    let created = create_and_open_archive(
        inputs,
        &path,
        &order.options,
        None,
        &StreamLimits::user_started(),
        &cancel,
        &mut |at| {
            if at.phase == CreatePhase::Opening {
                cancel.cancel();
            }
        },
    )
    .unwrap();
    assert!(matches!(created.snapshot, Err(NotOpened::Canceled)));
    creation.order = Some(order);
    creation.stage = Stage::Writing;
    let files = [folder.join("Field notes.z01"), path.clone()];
    assert_eq!(created.report.volumes, files);
    window.workspace.creation_finished(
        created.report,
        &path,
        ViewMode::List,
        Err(NotOpened::Canceled),
    );
    window.settle();
    let question = window.asked().last().cloned().unwrap();
    assert!(
        question
            .detail
            .contains("The packed files stay where they are.")
    );
    assert!(question.detail.contains("Field notes.z01"), "{question:?}");
    check_selection(&mut window, &desktop, &files);
    assert_eq!(
        std::fs::read(window.path("photo.raw")).unwrap(),
        vec![42; 100_000]
    );
    assert_eq!(std::fs::read(window.path("notes.txt")).unwrap(), b"meeting");
}

#[test]
fn a_batch_reveals_every_part_of_every_output() {
    let desktop = Arc::new(Shows::default());
    let mut window = parts(true, desktop.clone());
    window.create();
    let expected = [
        "photo.raw.zip.001",
        "photo.raw.zip.002",
        "notes.txt.zip.001",
    ]
    .map(|n| window.path(n));
    let asked = window.asked().last().cloned().unwrap();
    assert!(asked.detail.contains("photo.raw.zip.002"), "{asked:?}");
    check_selection(&mut window, &desktop, &expected);
}

#[test]
fn a_mismatched_list_of_parts_cannot_offer_a_finder_selection() {
    let window = parts(true, Arc::new(Shows::default()));
    let order = window.creation().order().unwrap();
    let CreationPlan::Separate(plan) = &order.inputs else {
        panic!("a batch")
    };
    let batch = create_archive_batch(
        plan,
        order.folder(),
        &order.options,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    for mismatch in ["sibling", "absent", "recovery"] {
        let mut reports = batch.archives.clone();
        let report = reports.iter_mut().find(|r| r.volumes.len() == 2).unwrap();
        match mismatch {
            "sibling" => report.volumes[1] = window.path("other.zip"),
            "absent" => report.volumes.clear(),
            _ => report.recovery_volumes.push(window.path("other.rev")),
        }
        let (rows, selection) =
            super::super::macos_results::saved_files(Some(&order), reports, true, false);
        assert!(!rows.is_empty());
        assert!(selection.is_empty(), "{mismatch}");
    }
}

#[test]
fn done_dismisses_one_report_for_four_outputs_without_revealing_them() {
    let desktop = Arc::new(Shows::default());
    let names = [
        "Field exports/Rain.txt",
        "Field exports/Route.csv",
        "Field readings/Lake.tsv",
        "Field readings/Wind.log",
    ];
    let mut window = Window::open(&names);
    window.workspace.set_desktop(desktop.clone());
    let exports = window.path("Field exports");
    let occupied = ["Field exports/Rain.txt.zip", "Field exports/Route.csv.zip"];
    for taken in occupied {
        window.write(taken, b"keep");
    }
    window.toggle(Step::Save, key::EACH, true);
    window.create();
    assert_eq!(
        window.status(),
        "",
        "the name check is over while the question is open"
    );
    window.answer("");
    assert!(window.can_create());
    assert_eq!(window.form().page, window.page_of(Step::Save));
    assert_eq!(std::fs::read_dir(&exports).unwrap().count(), 4);
    assert_eq!(
        std::fs::read_dir(window.path("Field readings"))
            .unwrap()
            .count(),
        2
    );
    window.create();
    window.answer("Use Free Names");
    let report = window
        .creation()
        .offer(window.workspace.appearance, true)
        .unwrap();
    assert_eq!(report.default_label(), "Done");
    let rows = report.details.unwrap();
    assert_eq!(rows.lines().count(), 4);
    for path in [
        "Rain.txt (1).zip",
        "Route.csv (1).zip",
        "Lake.tsv.zip",
        "Wind.log.zip",
    ] {
        let output = exports.join(path);
        assert!(rows.lines().any(|row| Path::new(row) == output), "{rows}");
        assert!(output.is_file());
    }
    window.answer("");
    assert!(window.workspace.new_archive.is_none());
    assert!(desktop.0.lock().unwrap().is_empty());
    for taken in occupied {
        assert_eq!(std::fs::read(window.path(taken)).unwrap(), b"keep");
    }
}

#[test]
fn paging_the_report_does_not_limit_the_selection_or_launch_finder() {
    let desktop = Arc::new(Shows::default());
    let names = ["a", "b", "c", "d", "e", "f", "g"];
    let mut window = Window::open(&names);
    window.workspace.set_desktop(desktop.clone());
    window.toggle(Step::Save, key::EACH, true);
    window.create();
    window.answer("Next Page");
    assert!(
        window
            .asked()
            .last()
            .unwrap()
            .detail
            .contains("Page 2 of 2")
    );
    assert!(desktop.0.lock().unwrap().is_empty());
    let expected = names.map(|n| window.path(&format!("{n}.zip")));
    check_selection(&mut window, &desktop, &expected);
}

#[test]
fn partial_result_identifies_the_remaining_inputs_and_only_reveals_verified_outputs() {
    for verified in [true, false] {
        let desktop = Arc::new(Shows::default());
        let mut window = Window::open(&["one.txt", "two.txt", "three.txt"]);
        window.workspace.set_desktop(desktop.clone());
        window.toggle(Step::Save, key::EACH, true);
        let creation = window.workspace.new_archive.as_mut().unwrap();
        let order = creation.order().unwrap();
        let CreationPlan::Separate(plan) = &order.inputs else {
            panic!("a batch")
        };
        let names: Vec<_> = plan
            .archives()
            .iter()
            .map(|p| p.inputs.single_file().unwrap().to_owned())
            .collect();
        let cancel = CancellationToken::new();
        let error = create_archive_batch(
            plan,
            order.folder(),
            &order.options,
            &StreamLimits::user_started(),
            &cancel,
            &mut |progress| {
                if progress.archive == 2 {
                    cancel.cancel();
                }
            },
        )
        .unwrap_err();
        let ArchiveError::CreateBatchIncomplete {
            published, cause, ..
        } = error
        else {
            panic!("{error}")
        };
        assert_eq!(published.len(), 1);
        let expected = order
            .folder()
            .join(plan.archives()[0].filename.as_ref().unwrap());
        creation.order = Some(order);
        creation.stage = Stage::Writing;
        window
            .workspace
            .creation_batch_stopped(published, verified, &cause);
        window.settle();
        let asked = window.asked().last().cloned().unwrap();
        for path in &names[1..] {
            assert!(
                asked
                    .detail
                    .contains(path.file_name().unwrap().to_str().unwrap()),
                "{asked:?}"
            );
        }
        if verified {
            check_selection(&mut window, &desktop, &[expected]);
        } else {
            assert!(!asked.labels.iter().any(|label| label == "Show in Finder"));
            window.answer("");
            assert!(desktop.0.lock().unwrap().is_empty());
        }
    }
}
