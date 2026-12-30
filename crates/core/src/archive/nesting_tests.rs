//! Tests for the levels of nested archives a window shows (#54).

use super::nesting::{
    FolderHistory, HISTORY_STEPS, Levels, NameOrdinal, NestedEntry, Step, named_as_archive,
    plain_archive_name,
};

/// The only entry with its name.
const UNIQUE: NameOrdinal = NameOrdinal {
    position: 1,
    count: 1,
};

fn entry(id: u64, name: &str) -> NestedEntry {
    NestedEntry {
        entry_id: id,
        name: name.into(),
        ordinal: UNIQUE,
        open_as: None,
        parent_revision: "revision-1".into(),
    }
}

fn folder(path: &str) -> Option<String> {
    Some(path.into())
}

/// What the window keeps of a level in these tests: its name.
type Kept = &'static str;

#[test]
fn a_folder_history_steps_back_and_forward_and_drops_what_was_ahead() {
    let mut history = FolderHistory::default();
    assert_eq!(history.current(), None);
    assert_eq!(history.peek(true), None);
    history.visit(folder("docs/"));
    history.visit(folder("docs/old/"));
    assert_eq!(history.step(true), Some(folder("docs/")));
    assert_eq!(history.step(true), Some(None));
    assert_eq!(history.step(true), None);
    assert_eq!(history.step(false), Some(folder("docs/")));
    // A new folder after a step back drops the steps that were ahead.
    history.visit(folder("data/"));
    assert_eq!(history.steps(), [None, folder("docs/"), folder("data/")]);
    assert_eq!(history.peek(false), None);

    for index in 0..HISTORY_STEPS * 2 {
        history.visit(folder(&format!("f{index}/")));
    }
    assert_eq!(history.steps().len(), HISTORY_STEPS);
    assert_eq!(history.index(), HISTORY_STEPS - 1);
}

#[test]
fn revisiting_an_earlier_root_keeps_the_intervening_visits() {
    let mut history = FolderHistory::default();
    history.visit(folder("docs/"));
    history.visit(None);
    history.visit(folder("docs/old/"));
    let original = history.clone();
    assert_eq!(history.revisit(usize::MAX), None);
    assert_eq!(history, original);
    assert_eq!(history.revisit(0), Some(None));
    assert_eq!(history.step(false), Some(folder("docs/")));
    assert_eq!(history.revisit(3), Some(folder("docs/old/")));
    assert_eq!(history, original);
}

#[test]
fn a_folder_history_follows_renames_and_settles_on_the_folder_shown() {
    let mut history = FolderHistory::default();
    history.visit(folder("docs/"));
    history.visit(folder("docs/old/"));
    history.visit(folder("data/"));
    history.rename(|path| {
        if let Some(rest) = path.strip_prefix("docs/") {
            *path = format!("papers/{rest}");
        }
    });
    history.retain(|path| path != "data/");
    history.settle(&folder("papers/old/"));
    assert_eq!(
        history.steps(),
        [None, folder("papers/"), folder("papers/old/")]
    );
    assert_eq!(history.current(), Some("papers/old/"));
    // A folder no step shows becomes the last step.
    history.settle(&folder("new/"));
    assert_eq!(history.current(), Some("new/"));
    assert!(!history.seek(&folder("gone/")));
}

#[test]
fn back_at_a_child_s_root_leaves_it_and_forward_opens_it_again_where_it_was() {
    let mut levels = Levels::<Kept>::default();
    let mut outer = FolderHistory::default();
    outer.visit(folder("docs/"));
    assert_eq!(levels.back(&outer), Some(Step::Folder));
    assert_eq!(levels.forward(&outer), None);

    let inner = entry(4, "docs/inner.zip");
    let mut child = levels.enter(outer, "outer.zip", inner.clone());
    assert_eq!(
        child,
        FolderHistory::default(),
        "a new child starts at its root"
    );
    assert_eq!(levels.depth(), 1);
    assert_eq!(levels.current_entry(), Some(&inner));
    child.visit(folder("sub/"));
    assert_eq!(levels.back(&child), Some(Step::Folder));
    child.step(true);
    // At the child's root, Back leaves the level.
    assert_eq!(levels.back(&child), Some(Step::Leave));
    let parent = levels.leave(child).expect("a level behind the child");
    assert_eq!(parent.kept, "outer.zip");
    assert_eq!(parent.child, inner);
    assert_eq!(parent.history.current(), Some("docs/"));
    assert_eq!(parent.child.folder().as_deref(), Some("docs/"));
    assert_eq!(parent.child.file_name(), "inner.zip");
    assert!(!levels.is_nested());

    // Forward opens the same entry again, and the child comes back with
    // its history: at its root, with sub/ ahead.
    assert_eq!(
        levels.forward(&parent.history),
        Some(Step::Enter(inner.clone()))
    );
    let child = levels.enter(parent.history, "outer.zip", inner);
    assert_eq!(child.current(), None);
    assert_eq!(child.peek(false), Some(&folder("sub/")));
    assert_eq!(levels.forward(&child), Some(Step::Folder));
}

#[test]
fn a_new_folder_or_another_entry_drops_the_child_forward_would_open() {
    let mut levels = Levels::<Kept>::default();
    let inner = entry(1, "inner.zip");
    let child = levels.enter(FolderHistory::default(), "outer.zip", inner.clone());
    let parent = levels.leave(child).unwrap();
    assert!(levels.ahead().is_some());
    levels.visited();
    assert_eq!(levels.forward(&parent.history), None);

    // Opening a different entry starts that child at its root and leaves
    // nothing ahead.
    let child = levels.enter(parent.history, "outer.zip", inner);
    let parent = levels.leave(child).unwrap();
    let other = entry(2, "other.zip");
    let child = levels.enter(parent.history, "outer.zip", other);
    assert_eq!(child, FolderHistory::default());
    assert!(levels.ahead().is_none());
}

#[test]
fn two_entries_with_the_same_name_are_told_apart_by_their_ids() {
    let mut levels = Levels::<Kept>::default();
    let first = entry(0, "inner.zip");
    let second = entry(1, "inner.zip");
    let mut child = levels.enter(FolderHistory::default(), "outer.zip", first.clone());
    child.visit(folder("deep/"));
    let parent = levels.leave(child).unwrap();
    // The second entry is another child, not the one Forward reopens.
    let child = levels.enter(parent.history, "outer.zip", second.clone());
    assert_eq!(child, FolderHistory::default());
    let parent = levels.leave(child).unwrap();
    assert_eq!(levels.ahead().map(|revisit| &revisit.entry), Some(&second));
    assert_eq!(parent.child, second);
    assert_ne!(first, second);
}

#[test]
fn three_levels_leave_one_at_a_time_and_forward_goes_back_down_the_chain() {
    let mut levels = Levels::<Kept>::default();
    let one = entry(3, "one.zip");
    let two = entry(5, "a/two.tar.gz");
    let three = entry(0, "three.rar");
    let level1 = levels.enter(FolderHistory::default(), "file", one.clone());
    let mut level2 = levels.enter(level1, "one", two.clone());
    level2.visit(folder("x/"));
    let level3 = levels.enter(level2, "two", three.clone());
    assert_eq!(levels.depth(), 3);
    let kept: Vec<_> = levels.outer().iter().map(|outer| outer.kept).collect();
    assert_eq!(kept, ["file", "one", "two"]);

    // The path bar leaves two levels at once: each level left is ahead of
    // the one behind it, in order.
    let back2 = levels.leave(level3).unwrap();
    assert_eq!(back2.history.current(), Some("x/"));
    let back1 = levels.leave(back2.history).unwrap();
    assert_eq!(levels.depth(), 1);
    let revisit = levels.ahead().unwrap();
    assert_eq!(revisit.entry, two);
    assert_eq!(revisit.history.current(), Some("x/"));
    assert_eq!(revisit.then.as_ref().map(|then| &then.entry), Some(&three));

    // Forward reopens two at x/, then three.
    let level2 = levels.enter(back1.history, back1.kept, two);
    assert_eq!(level2.current(), Some("x/"));
    assert_eq!(levels.forward(&level2), Some(Step::Enter(three.clone())));
    let level3 = levels.enter(level2, "two", three);
    assert_eq!(levels.forward(&level3), None);
    assert_eq!(levels.depth(), 3);

    // Another file, or closing the window, drops every level.
    let dropped = levels.clear();
    assert_eq!(dropped.len(), 3);
    assert_eq!(dropped[0].child, one);
    assert!(!levels.is_nested());
    assert!(levels.ahead().is_none());
}

#[test]
fn back_at_the_file_s_own_root_goes_nowhere() {
    let mut levels = Levels::<Kept>::default();
    assert_eq!(levels.back(&FolderHistory::default()), None);
    assert!(levels.leave(FolderHistory::default()).is_none());
    assert!(levels.clear().is_empty());
}

#[test]
fn an_archive_is_named_by_the_extension_of_a_format_this_build_opens() {
    for name in ["docs/inner.zip", "a/b.RAR", "data.tar.gz", "set.7z"] {
        assert!(named_as_archive(name), "{name}");
    }
    for name in ["docs/readme.txt", "zip", "inner.zip/", "cover.png"] {
        assert!(!named_as_archive(name), "{name}");
    }
}

/// Only names of formats that are nothing but archives open without a
/// question (#1057). A name that another program may own is not one, whether
/// or not this build lists it as an archive.
#[test]
fn a_plain_archive_name_is_not_the_name_of_an_app_a_disk_or_a_book() {
    for name in [
        "docs/inner.zip",
        "a/b.RAR",
        "data.tar.gz",
        "data.TGZ",
        "set.7z",
        "log.xz",
        "old.LZH",
    ] {
        assert!(plain_archive_name(name), "{name}");
    }
    for name in [
        "game.apk",
        "game.xapk",
        "game.apks",
        "game.apkm",
        "app.aab",
        "App.ipa",
        "tool.jar",
        "book.cbz",
        "book.cbr",
        "book.epub",
        "map.w3x",
        "game.pck",
        "mail.pst",
        "disk.e01",
        "part.001",
        "report.docx",
        "disk.iso",
        "disk.dmg",
        "setup.msi",
        "tool.deb",
        "tool.rpm",
        "App.pkg",
        "letter.eml",
        "help.chm",
        "notes.txt",
        "zip",
        "inner.zip/",
    ] {
        assert!(!plain_archive_name(name), "{name}");
    }
}

#[test]
fn a_plain_archive_name_is_one_this_build_opens() {
    for extension in [
        "zip", "7z", "rar", "tar", "tgz", "taz", "tbz", "tbz2", "tb2", "txz", "tzst", "gz", "z",
        "zz", "bz2", "bz", "xz", "lzma", "zst", "zstd", "br", "lz", "lz4", "tlz4", "lzo", "tzo",
        "lzh", "lha", "lzs", "pma", "arj", "a01", "a99", "arc", "ark", "ace", "c00", "sit", "sea",
        "hqx", "hcx", "cab", "wim", "swm", "esd", "a", "cpio", "cpgz", "aar", "yaa", "xar", "asar",
        "vpk", "mpq", "rpa", "rgss3a",
    ] {
        let name = format!("file.{extension}");
        assert!(named_as_archive(&name), "{name}");
        assert!(plain_archive_name(&name.to_uppercase()), "{name}");
    }
}

#[test]
fn an_entry_is_the_same_by_its_id_in_one_revision_whatever_its_name_reads_as() {
    let read_first = entry(4, "docs/\u{c7}\u{fc}.zip");
    // The parent's filenames read in another encoding: the same revision.
    let read_again = NestedEntry {
        name: "docs/АБ.zip".into(),
        ..read_first.clone()
    };
    assert!(read_first.same_entry(&read_again));
    // The parent read again with other metadata: the same ID holds the
    // same entry only under the same name.
    let reopened = NestedEntry {
        parent_revision: "revision-2".into(),
        ..read_first.clone()
    };
    assert!(read_first.same_entry(&reopened));
    let replaced = NestedEntry {
        name: "docs/other.zip".into(),
        ..reopened.clone()
    };
    assert!(!read_first.same_entry(&replaced));
    assert!(!read_first.same_entry(&entry(5, "docs/\u{c7}\u{fc}.zip")));

    // Forward into the renamed entry opens the child where it was left.
    let mut levels = Levels::<Kept>::default();
    let mut child = levels.enter(FolderHistory::default(), "outer.zip", read_first);
    child.visit(folder("sub/"));
    let outer = levels.leave(child.clone()).unwrap();
    assert_eq!(
        levels.forward(&outer.history),
        Some(Step::Enter(outer.child.clone()))
    );
    let restored = levels.enter(outer.history, outer.kept, read_again);
    assert_eq!(restored, child);
}

#[test]
fn after_a_new_reading_an_id_names_the_same_entry_only_in_its_place_among_its_namesakes() {
    let first_of_two = NestedEntry {
        ordinal: NameOrdinal {
            position: 1,
            count: 2,
        },
        ..entry(3, "inner.zip")
    };
    // The same revision: the ID alone names the entry.
    let counted_again = NestedEntry {
        ordinal: UNIQUE,
        ..first_of_two.clone()
    };
    assert!(first_of_two.same_entry(&counted_again));
    // Another revision: the same name in the same place.
    let reopened = NestedEntry {
        parent_revision: "revision-2".into(),
        ..first_of_two.clone()
    };
    assert!(first_of_two.same_entry(&reopened));
    // An entry removed before both: the ID is the second inner.zip now.
    let shifted = NestedEntry {
        ordinal: NameOrdinal {
            position: 2,
            count: 2,
        },
        ..reopened.clone()
    };
    assert!(!first_of_two.same_entry(&shifted));
    // The entry itself removed: the next one by its name took its ID.
    let replaced = NestedEntry {
        ordinal: UNIQUE,
        ..reopened
    };
    assert!(!first_of_two.same_entry(&replaced));

    // The other entry starts at its root and drops the chain below the
    // one that was left.
    let mut levels = Levels::<Kept>::default();
    let mut child = levels.enter(FolderHistory::default(), "outer.zip", first_of_two);
    child.visit(folder("deep/"));
    let grandchild = levels.enter(child, "inner.zip", entry(0, "deep/g.zip"));
    let child = levels.leave(grandchild).unwrap();
    let outer = levels.leave(child.history).unwrap();
    assert!(levels.ahead().is_some());
    let opened = levels.enter(outer.history, outer.kept, shifted);
    assert_eq!(opened, FolderHistory::default());
    assert!(levels.ahead().is_none());
}
