//! What an answer means for the others, and what the pages say when
//! something is not as it was expected.

use arcforge_core::archive::InputExtras;
use arcforge_core::archive::credentials::{
    CredentialId, CredentialKey, MemoryStore, RememberedPasswords, StoreKind,
};
use arcforge_core::archive::post_action::PostActionPlan;
use arcforge_core::archive::preset::{DestinationPolicy, Preset, PresetFormat};
use arcforge_core::archive::sevenz::SevenZipWriteOptions;

use super::*;
use crate::PresetChoice;

/// New Archive in a workspace that has one saved preset.
fn with_preset(name: &str, preset: impl FnOnce(&Path) -> CreatePreset) -> Window {
    let mut window = Window::new();
    let mut settings = Settings::default();
    let mut presets = settings.presets();
    let preset = preset(window.folder.path());
    presets.add(name, Preset::Create(preset)).unwrap();
    settings.set_presets(&presets);
    let file = window.path("settings/settings.json");
    std::fs::create_dir(window.path("settings")).unwrap();
    settings.save(&file).unwrap();
    window.workspace.load_settings(file, &window.context);
    window
}

fn start_with_preset(window: &mut Window, file: &str) {
    window.write(file, b"meeting notes");
    window.workspace.dispatch_command(
        WorkspaceCommand::NewArchiveWith(PresetChoice::Listed(0)),
        &window.context,
    );
    window.send(FormEvent::Files(vec![window.path(file)]));
}

/// The archive goes where the preset says, or nowhere. Beside the files is
/// another place, and nobody looks for the archive there.
#[test]
fn without_the_folder_of_the_preset_create_waits_for_another_one() {
    let mut window = with_preset("Away", |folder| CreatePreset {
        format: Some(PresetFormat::Zip),
        destination: Some(DestinationPolicy::Folder(folder.join("Archives"))),
        ..CreatePreset::default()
    });
    start_with_preset(&mut window, "notes.txt");
    // Create before anybody knows it.
    window.send(FormEvent::Finish);
    window.settle();
    assert!(!window.path("notes.txt.zip").exists());
    assert_eq!(window.form().page, window.page_of(Step::Save));
    assert!(!window.can_create());
    assert!(window.status().contains("Archives"), "{}", window.status());
    assert_eq!(window.state(Step::Save), "Choose a folder");
    let note = window.row(Step::Save, key::NO_FOLDER);
    assert!(note.label.contains("Archives") && note.label.contains("is not there"));
    let Control::Choice { options, selected } = window.row(Step::Save, key::FOLDER).control else {
        panic!("a pop-up of folders");
    };
    assert!(selected >= options.len(), "none of {options:?} is chosen");

    let here = window.folder.path().to_path_buf();
    window.workspace.creation_folder_picked(Some(here));
    window.settle();
    assert!(window.find(Step::Save, key::NO_FOLDER).is_none());
    window.create();
    assert!(window.path("notes.txt.zip").exists());
}

/// The files are read already when the preset is chosen on the page.
#[test]
fn a_preset_chosen_on_the_page_brings_its_password_and_its_folder() {
    let id = CredentialId::new().unwrap();
    let mut window = with_preset("Mail", |folder| CreatePreset {
        format: Some(PresetFormat::Zip),
        password: Some(PasswordPolicy::Stored(id.clone())),
        destination: Some(DestinationPolicy::Folder(folder.join("Archives"))),
        ..CreatePreset::default()
    });
    let store = RememberedPasswords::new(Arc::new(MemoryStore::new(StoreKind::Keychain)));
    let password = ArchivePassword::new("tree frog".into()).unwrap();
    store
        .remember(&CredentialKey::for_preset(&id), &password)
        .unwrap();
    window.workspace.set_credential_store(store);
    window.start(&["notes.txt"]);
    assert!(window.can_create());
    window.choose(Step::Purpose, key::PRESET, "Mail");
    assert_eq!(window.state(Step::Protection), "Password");
    assert!(window.find(Step::Protection, key::STORED).is_some());
    assert!(!window.can_create(), "its folder is not there");
    std::fs::create_dir(window.path("Archives")).unwrap();
    let folder = window.path("Archives");
    window.workspace.creation_folder_picked(Some(folder));
    window.create();
    let document = window.workspace.document.as_ref().unwrap();
    assert!(
        document
            .snapshot
            .entries
            .iter()
            .all(|entry| entry.encrypted)
    );
}

#[test]
fn an_own_size_goes_with_the_parts() {
    let wrong = |window: &mut Window| {
        window.choose(Step::Parts, key::PARTS, "Several parts");
        window.choose(Step::Parts, key::PART_SIZE, "Another size");
        window.text(Step::Parts, key::OWN_SIZE, "abc");
        assert!(!window.can_create());
    };
    let no_preset = FormEvent::Choose {
        row: key::PRESET,
        option: 0,
    };
    let mut window = Window::open(&["notes.txt"]);
    wrong(&mut window);
    window.send(no_preset.clone());
    window.settle();
    assert!(window.can_create(), "{}", window.status());
    // The page and the archive have the same size again.
    window.choose(Step::Parts, key::PARTS, "Several parts");
    window.choose(Step::Parts, key::PART_SIZE, "Another size");
    window.text(Step::Parts, key::OWN_SIZE, "250 MB");
    window.send(no_preset);
    window.settle();
    window.choose(Step::Parts, key::PARTS, "Several parts");
    assert!(window.find(Step::Parts, key::OWN_SIZE).is_none());
    assert_eq!(window.chosen(Step::Parts, key::PART_SIZE), "100 MB");
    assert_eq!(window.draft().part_size(), Some(100_000_000));

    // A format without parts has no field to correct the size in.
    let mut window = Window::open(&["notes.txt"]);
    window
        .workspace
        .new_archive
        .as_mut()
        .unwrap()
        .self_extracting_host = true;
    wrong(&mut window);
    window.kind("Self-extracting 7z");
    assert!(window.can_create(), "{}", window.status());
    window.kind("ZIP");
    assert!(!window.can_create());
    assert!(window.find(Step::Parts, key::OWN_SIZE).is_some());
}

#[test]
fn a_purpose_has_its_values_whatever_the_last_archive_had() {
    let mut window = Window::open(&["notes.txt"]);
    window.kind("7z");
    window.toggle(Step::Compression, key::ADVANCED, true);
    window.toggle(Step::Compression, key::SOLID, true);
    window.choose(Step::Compression, key::DICTIONARY, "4 KiB");
    window.choose(Step::Compression, key::BLOCK, "1 MiB");
    window.create();

    // The next one starts with them, as the choice of a format.
    window.start(&["next.txt"]);
    let CreateFormat::SevenZip(last) = window.draft().format() else {
        panic!("a 7z");
    };
    assert_eq!(last.dictionary_size, Some(4096));
    assert_eq!(
        window.chosen(Step::Purpose, key::PURPOSE),
        "I choose the format myself"
    );
    window.choose(Step::Purpose, key::PURPOSE, "As small as possible");
    assert_eq!(
        window.draft().format(),
        CreateFormat::SevenZip(SevenZipWriteOptions {
            solid: true,
            ..SevenZipWriteOptions::level(9)
        })
    );
}

/// The window closes while the archive is written, and its fields go with
/// it. The next window fills them, so that what is there is what counts.
#[test]
fn after_a_failure_the_fields_have_the_password_again() {
    let mut window = Window::open(&["notes.txt", "data.csv"]);
    let entered = |window: &mut Window| {
        let Control::NewPassword(fields) = window.row(Step::Protection, key::PASSWORD).control
        else {
            panic!("the fields");
        };
        fields.entered.make().map(|secret| secret.text().to_owned())
    };
    window.choose(Step::Protection, key::PROTECT, "A password for the files");
    assert_eq!(entered(&mut window), None);
    window.password(PasswordEntry::Differs);
    assert_eq!(entered(&mut window), None);
    // Use this test's unique temporary directory name as the text to restore.
    let password = window
        .folder
        .path()
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    window.password(same(&password));
    // Without one of the two, the archive has the other. Without both there is
    // nothing to pack.
    for name in ["notes.txt", "data.csv"] {
        std::fs::remove_file(window.path(name)).unwrap();
    }
    window.create();
    assert!(window.workspace.new_archive.is_some(), "it failed");
    assert_eq!(window.state(Step::Protection), "Password");
    assert_eq!(entered(&mut window), Some(password));
    window.password(PasswordEntry::Empty);
    assert_eq!(entered(&mut window), None);
}

/// Create goes on without the attributes, and the report has the sentence
/// that the summary could not have yet.
#[test]
fn what_the_archive_does_not_keep_is_said_afterward_when_it_was_not_known() {
    let mut window = Window::open(&["notes.txt"]);
    let creation = window.workspace.new_archive.as_mut().unwrap();
    let before: *const Attributes = creation.attributes.as_ref().unwrap().question();
    window.kind("7z");
    let creation = window.workspace.new_archive.as_mut().unwrap();
    let after: *const Attributes = creation.attributes.as_ref().unwrap().question();
    assert_eq!(before, after, "the same files are looked at once");

    let (waiting, answer) = Aside::held(Attributes {
        plan: creation.inputs.clone().unwrap(),
        sources: creation.sources.clone(),
        filter: None,
        gitignore: false,
    });
    creation.attributes = Some(waiting);
    assert!(!window.row(Step::Save, key::SUMMARY).label.contains("keep"));
    let context = window.context.clone();
    window.send(FormEvent::Finish);
    for _ in 0..8 {
        window.workspace.service_creation(&NoNativeParent, &context);
        if window.workspace.current.is_some() || window.workspace.operations.busy() {
            finish_job(&mut window.workspace);
        }
    }
    assert_eq!(window.entries(), ["notes.txt"]);
    answer
        .send(InputExtras {
            other_owner: true,
            ..InputExtras::default()
        })
        .unwrap();
    window.workspace.service_creation(&NoNativeParent, &context);
    assert_eq!(
        window.workspace.error.as_deref(),
        Some(
            "“notes.txt.7z” was created. Some files belong to other users. The archive does not keep who owns them."
        )
    );
}

/// The reason stands beside the text that it is about, and no line on the
/// page goes on with another size.
#[test]
fn a_size_that_is_refused_says_why_beside_it() {
    let mut window = Window::open(&["notes.txt"]);
    window.choose(Step::Parts, key::PARTS, "Several parts");
    window.choose(Step::Parts, key::PART_SIZE, "Another size");
    let details = |window: &mut Window, text: &str| {
        window.text(Step::Parts, key::OWN_SIZE, text);
        let [size, own] =
            [key::PART_SIZE, key::OWN_SIZE].map(|row| window.row(Step::Parts, row).detail);
        (size, own, window.status())
    };
    for text in ["10", "10 GB", "abc"] {
        let (size, own, status) = details(&mut window, text);
        assert_eq!(size, "", "{text}");
        assert!(!own.is_empty() && own != "A number and MB or GB.", "{text}");
        assert_eq!(own, status, "{text}");
        assert_eq!(window.state(Step::Parts), "Size not possible", "{text}");
    }
    let (size, own, status) = details(&mut window, "250 MB");
    #[cfg(target_os = "macos")]
    assert_eq!(size, "All files fit into one part. Open “notes.txt.zip”.");
    #[cfg(not(target_os = "macos"))]
    assert_eq!(size, "All files fit into one part.");
    assert_eq!(
        (own.as_str(), status.as_str()),
        ("A number and MB or GB.", "")
    );
}

#[test]
fn the_summary_says_what_happens_to_the_files_and_what_is_missing() {
    let mut window = Window::open(&["notes.txt", "data.csv"]);
    window.choose(Step::Purpose, key::PURPOSE, "A backup that can be repaired");
    window.choose(Step::Parts, key::PARTS, "Several parts");
    window.choose(Step::Parts, key::SPARE, "10% of the parts");
    window.choose(Step::Protection, key::PROTECT, "A password for the files");
    let summary = |window: &mut Window| window.row(Step::Save, key::SUMMARY).label;
    let after = |window: &mut Window, plan| {
        window.workspace.new_archive.as_mut().unwrap().draft.after = plan;
    };
    let text = summary(&mut window);
    assert!(text.contains("The password is still missing."), "{text}");
    assert!(!text.contains("Protected"), "{text}");
    assert!(text.ends_with("Spare parts: 10% of the parts."), "{text}");
    window.password(same("tree frog"));
    let trash = PostActionPlan {
        sources: SourceAction::Trash,
        notify: true,
        ..PostActionPlan::default()
    };
    after(&mut window, trash);
    let text = summary(&mut window);
    assert!(text.contains("Protected with a password."), "{text}");
    let end = if cfg!(windows) {
        "Afterward the packed files go to the Recycle Bin and a notification comes."
    } else {
        "Afterward the packed files go to the Trash and a notification comes."
    };
    assert!(text.ends_with(end), "{text}");
    let moved = PostActionPlan {
        sources: SourceAction::Move {
            folder: "/archive/packed".into(),
        },
        ..PostActionPlan::default()
    };
    after(&mut window, moved);
    let text = summary(&mut window);
    assert!(
        text.ends_with("Afterward the packed files move to packed."),
        "{text}"
    );
}

/// RAR 5 has what the old version has not.
#[test]
fn what_a_rar_4_in_parts_has_not_is_not_said_of_every_rar() {
    let mut window = Window::open(&["notes.txt"]);
    window.kind("RAR");
    window.choose(Step::Parts, key::RECOVERY, "3%");
    window.choose(Step::Parts, key::PARTS, "Several parts");
    window.toggle(Step::Compression, key::ADVANCED, true);
    window.choose(Step::Compression, key::RAR, "RAR 4");
    let note = window.row(Step::Purpose, key::UNUSED).label;
    assert_eq!(
        note,
        "A RAR 4 in parts has no recovery data. This choice is not used."
    );
}

#[test]
fn only_a_choice_that_somebody_made_is_named_as_not_used() {
    let mut window = Window::open(&["notes.txt"]);
    window.choose(Step::Purpose, key::PURPOSE, "As small as possible");
    window.kind("ZIP");
    assert!(window.find(Step::Purpose, key::UNUSED).is_none());
    window.choose(Step::Purpose, key::PURPOSE, "Send it to anyone");
    assert_eq!(window.state(Step::Compression), "Normal");
    window.kind("7z");
    window.toggle(Step::Compression, key::ADVANCED, true);
    window.toggle(Step::Compression, key::SOLID, true);
    window.kind("ZIP");
    let note = window.row(Step::Purpose, key::UNUSED).label;
    assert!(note.contains("no solid compression"), "{note}");
}

#[test]
fn the_folder_of_the_preset_stays_one_of_the_choices() {
    let mut window = with_preset("Pack", |folder| CreatePreset {
        after: Some(PostActionPlan {
            sources: SourceAction::Move {
                folder: folder.join("packed"),
            },
            ..PostActionPlan::default()
        }),
        ..CreatePreset::default()
    });
    start_with_preset(&mut window, "notes.txt");
    window.settle();
    // The page shows this row on a desktop with a Trash.
    let choose = |window: &mut Window, title: &str| {
        let row = window.creation().after_rows().remove(0);
        let Control::Choice { options, selected } = row.control else {
            panic!("a pop-up");
        };
        let option = options.iter().position(|option| option == title);
        window.send(FormEvent::Choose {
            row: key::SOURCES,
            option: option.unwrap_or_else(|| panic!("no {title} in {options:?}")),
        });
        options[selected].clone()
    };
    let before = choose(&mut window, "Leave them where they are");
    assert_eq!(before, "Move to packed");
    let before = choose(&mut window, "Move to packed");
    assert_eq!(before, "Leave them where they are");
    let folder = window.path("packed");
    assert_eq!(window.draft().after.sources, SourceAction::Move { folder });
}

#[test]
fn cancel_stops_the_reading_of_the_files() {
    let mut window = Window::new();
    window.write("notes.txt", b"notes");
    window
        .workspace
        .dispatch_command(WorkspaceCommand::NewArchive, &window.context);
    window.send(FormEvent::Files(vec![window.path("notes.txt")]));
    let context = window.context.clone();
    window.workspace.service_creation(&NoNativeParent, &context);
    assert!(window.workspace.current.is_some(), "it reads them");
    window.send(FormEvent::Closed);
    assert!(window.workspace.current.is_none(), "nobody waits for it");
    assert_eq!(window.workspace.status, "New Archive canceled.");
}

#[test]
fn a_cab_without_files_says_so_before_create() {
    let mut window = Window::new();
    window
        .workspace
        .dispatch_command(WorkspaceCommand::NewArchive, &window.context);
    window.press(Step::Files, key::EMPTY);
    window.kind("CAB");
    assert!(!window.can_create());
    assert_eq!(
        window.status(),
        "A CAB cannot be empty. Add files or folders first."
    );
    window.kind("ZIP");
    assert_eq!(window.status(), "Choose a folder for the archive.");
}

/// The page has the first 1,000 rows of a list. The search looks in all.
#[test]
fn the_search_finds_files_that_a_long_list_does_not_show() {
    let mut window = Window::new();
    for number in 0..1200 {
        window.write(&format!("many/{number}.txt"), b"");
    }
    window
        .workspace
        .dispatch_command(WorkspaceCommand::NewArchive, &window.context);
    let files = (0..1200).map(|number| window.path(&format!("many/{number}.txt")));
    window.send(FormEvent::Files(files.collect()));
    window.settle();
    let table = |window: &mut Window| {
        let row = window.row(Step::Files, key::FILES);
        let Control::Table(table) = row.control else {
            panic!("a list");
        };
        (row.detail, table)
    };
    let search = |window: &mut Window, text: &str| {
        window.send(FormEvent::Search {
            row: key::FILES,
            text: text.into(),
        });
        window.settle();
    };
    let last = window.creation().sources.last().unwrap().clone();
    let name = last.file_name().unwrap().to_string_lossy().into_owned();
    for view in [contents::View::Chosen, contents::View::All] {
        let filter = contents::View::ALL.iter().position(|it| *it == view);
        window.send(FormEvent::Filter {
            row: key::FILES,
            filter: filter.unwrap(),
        });
        search(&mut window, "");
        let (detail, list) = table(&mut window);
        assert_eq!(
            detail,
            "The list shows the first 1,000 of 1,200. The search finds the others."
        );
        assert_eq!(list.rows.len(), 1000);
        assert!(!list.rows.iter().any(|row| row.cells[0].ends_with(&name)));
        search(&mut window, &name);
        let (detail, list) = table(&mut window);
        assert_eq!(detail, "");
        assert!(list.rows.iter().any(|row| row.cells[0].ends_with(&name)));
        assert_eq!(list.matching(&name).len(), list.rows.len());
    }
    // What was found can be removed.
    window.send(FormEvent::Filter {
        row: key::FILES,
        filter: 0,
    });
    window.settle();
    window.send(FormEvent::TableButton {
        row: key::FILES,
        button: button::REMOVE,
        item: Some(contents::key(&last)),
    });
    window.settle();
    assert!(!window.creation().sources.contains(&last));
    // A short list needs no search.
    let window = &mut Window::open(&["notes.txt"]);
    assert!(table(window).1.search.is_none());
}

/// A file that nobody may read is named with the plan, and one that only
/// shows it when it is read, with the next one. Create Anyway leaves both out
/// and says so.
#[cfg(unix)]
#[test]
fn a_file_that_cannot_be_read_is_named_and_left_out() {
    use std::os::unix::fs::PermissionsExt as _;
    let set_mode = |path: &Path, mode| {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    for late in [false, true] {
        let mut window = Window::new();
        window.write("closed.txt", b"closed");
        let closed = window.path("closed.txt");
        if !late {
            set_mode(&closed, 0);
        }
        window.start(&["notes.txt"]);
        window.send(FormEvent::Files(vec![closed.clone()]));
        window.settle();
        if late {
            set_mode(&closed, 0);
            window.create();
            assert_eq!(window.form().page, window.page_of(Step::Files));
        }
        assert_eq!(window.status(), "1 item cannot be packed.");
        assert_eq!(window.form().assistant.unwrap().finish, "Create Anyway");
        window.press(Step::Files, key::LEFT_OUT);
        let Control::Table(table) = window.row(Step::Files, key::FILES).control else {
            panic!("a list");
        };
        assert!(table.rows[0].cells[2].starts_with("Could not be read"));
        window.create();
        let said = window.workspace.error.take().expect("the report says it");
        assert!(
            said.starts_with("“closed.txt” is not in the archive: it could not be read"),
            "{said}"
        );
        assert_eq!(window.entries(), ["notes.txt"]);
        set_mode(&closed, 0o644);
    }
}
