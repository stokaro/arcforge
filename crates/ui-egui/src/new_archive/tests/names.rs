//! The name and the place of a new archive.

use arcforge_core::archive::preset::PresetFormat;

use super::*;

#[cfg(unix)]
#[test]
fn an_error_of_the_folder_names_it_where_another_one_can_be_chosen() {
    use std::os::unix::fs::PermissionsExt as _;
    let mut window = Window::open(&["notes.txt"]);
    let locked = window.path("locked");
    std::fs::create_dir(&locked).unwrap();
    let mode =
        |mode| std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(mode)).unwrap();
    mode(0o555);
    window
        .workspace
        .creation_folder_picked(Some(locked.clone()));
    window.settle();
    window.create();
    assert_eq!(window.form().page, window.page_of(Step::Save));
    let problem = window.row(Step::Save, key::PROBLEM).label;
    assert!(problem.contains("locked"), "{problem}");
    assert!(problem.contains("Permission denied"), "{problem}");
    mode(0o755);
    window.create();
    assert_eq!(window.entries(), ["notes.txt"]);
}

#[test]
fn a_name_that_no_file_can_have_is_refused_on_the_page() {
    const TOO_LONG: &str = "This name is too long. Choose a shorter one.";
    let mut window = Window::open(&["notes.txt"]);
    window.text(Step::Save, key::NAME, &"n".repeat(300));
    assert!(!window.can_create());
    assert_eq!(window.status(), TOO_LONG);
    window.text(Step::Save, key::NAME, &format!("{}.zip", "n".repeat(251)));
    assert!(window.can_create(), "{}", window.status());
    // The files of a set have a number more.
    window.choose(Step::Parts, key::PARTS, "Several parts");
    assert_eq!(window.status(), TOO_LONG);
    window.choose(Step::Parts, key::PARTS, "One file");
    window.create();
    assert_eq!(window.entries(), ["notes.txt"]);
}

/// A file can have a name to which nothing more can be added.
#[test]
fn a_proposed_name_and_a_free_one_are_never_too_long() {
    let long = "n".repeat(251) + ".txt";
    for _ in 0..2 {
        let mut window = Window::open(&[&long]);
        assert!(window.can_create(), "{}", window.status());
        window.create();
        assert!(window.asked().is_empty());
        window.start(&[&long]);
        window.create();
        let asked = window.asked()[0].clone();
        assert!(asked.labels[0].contains("(1)"), "{asked:?}");
        window.answer(&asked.labels[0]);
        let name = window.archive().file_name().unwrap().len();
        assert_eq!(name, 255);
    }
}

/// All names are looked at before the first archive is written, and there is
/// one question for all of them.
#[test]
fn taken_names_of_several_archives_are_one_question() {
    let mut window = Window::open(&["notes.txt", "data.csv", "plan.md"]);
    let earlier = ["notes.txt.zip", "notes.txt (1).zip", "data.csv.zip"];
    for name in earlier {
        window.write(name, b"an earlier archive");
    }
    window.toggle(Step::Save, key::EACH, true);
    let use_free = platform_case("Use Free Names");
    window.create();
    let asked = window.asked().last().cloned().unwrap();
    assert_eq!(asked.question, "2 names are taken.");
    assert!(asked.detail.contains("“notes.txt.zip”"), "{asked:?}");
    assert!(asked.detail.contains("“data.csv.zip”"), "{asked:?}");
    assert_eq!(asked.labels, [use_free.as_str()], "nothing is replaced");
    window.answer("");
    assert!(window.can_create(), "the pages are open again");
    assert!(!window.path("plan.md.zip").exists(), "nothing was written");

    window.create();
    window.answer(&use_free);
    for name in ["notes.txt (2).zip", "data.csv (1).zip", "plan.md.zip"] {
        assert!(window.path(name).exists(), "{name}");
    }
    for name in earlier {
        let data = std::fs::read(window.path(name)).unwrap();
        assert_eq!(data, b"an earlier archive", "{name}");
    }
    let result = window.asked().last().cloned().unwrap();
    assert!(result.detail.starts_with("Created 3 ZIP archives."));
}

#[test]
fn one_taken_name_of_several_archives_is_one_name() {
    let mut window = Window::open(&["notes.txt", "data.csv"]);
    window.write("notes.txt.zip", b"an earlier archive");
    window.toggle(Step::Save, key::EACH, true);
    window.create();
    let asked = window.asked().last().cloned().unwrap();
    assert_eq!(asked.question, "1 name is taken.");
    assert!(asked.detail.contains("“notes.txt (1).zip”"), "{asked:?}");
}

/// The usual name is proposed, and the page says that it is not the one of
/// the preset.
#[test]
fn a_name_pattern_that_gives_no_name_is_said_on_the_page() {
    let pattern = NamePattern::parse("Sent-to-the-office-{name}").unwrap();
    let mut window = Window::new();
    let long = "n".repeat(240);
    for (name, works) in [("short", true), (&*long, false)] {
        window.start(&[name]);
        let creation = window.workspace.new_archive.as_mut().unwrap();
        assert_eq!(
            creation.draft.kind.preset(creation.draft.rar),
            PresetFormat::Zip
        );
        creation.draft.name_pattern = Some(pattern.clone());
        window.settle();
        let name_field = window.row(Step::Save, key::NAME).control;
        let Control::Text { value, .. } = name_field else {
            panic!("the name");
        };
        assert_eq!(value.starts_with("Sent-to-the-office-"), works);
        let note = window.find(Step::Save, key::NO_PATTERN);
        assert_eq!(note.is_none(), works);
        if let Some(note) = note {
            assert!(note.label.contains("255 bytes"), "{}", note.label);
            assert!(
                window.status().contains("usual name"),
                "{}",
                window.status()
            );
        }
        assert!(window.can_create());
        window.send(FormEvent::Closed);
    }
}

#[test]
fn a_pattern_that_gives_two_archives_one_name_gives_way_to_the_usual_names() {
    let mut window = Window::new();
    window.write("one/notes.txt", b"notes");
    window.write("two/notes.txt", b"notes");
    window
        .workspace
        .dispatch_command(WorkspaceCommand::NewArchive, &window.context);
    let files = ["one/notes.txt", "two/notes.txt"].map(|name| window.path(name));
    window.send(FormEvent::Files(files.to_vec()));
    let creation = window.workspace.new_archive.as_mut().unwrap();
    creation.draft.name_pattern = Some(NamePattern::parse("Sent-{name}").unwrap());
    creation.draft.each = true;
    // Create waits for the files, and stops at the names that are not those
    // of the preset.
    window.send(FormEvent::Finish);
    window.settle();
    assert_eq!(window.form().page, window.page_of(Step::Save));
    assert!(!window.path("one/notes.txt.zip").exists());
    assert!(window.can_create(), "{}", window.status());
    let note = window.row(Step::Save, key::NO_PATTERN).label;
    assert!(note.contains("the same output name"), "{note}");
    window.create();
    assert!(window.path("one/notes.txt.zip").exists());
    assert!(window.path("one/notes.txt (2).zip").exists());
}
