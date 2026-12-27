//! The name and the place of a new archive.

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
