//! What an answer means for the others, and what the pages say when
//! something is not as it was expected.

use arcforge_core::archive::InputExtras;
use arcforge_core::archive::credentials::{
    CredentialId, CredentialKey, MemoryStore, RememberedPasswords, StoreKind,
};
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
    window.password(same("tree frog"));
    std::fs::remove_file(window.path("notes.txt")).unwrap();
    window.create();
    assert!(window.workspace.new_archive.is_some(), "it failed");
    assert_eq!(window.state(Step::Protection), "Password");
    assert_eq!(entered(&mut window).as_deref(), Some("tree frog"));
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
