//! Exercise the public folder view against ordinary independent archives.

use super::*;
use crate::archive::folder_index::{FolderIndex, FolderPlatform, ItemId, Omission};

fn listing(names: &[&str]) -> (TempArchive, ArchiveSnapshot) {
    let entries: Vec<_> = names
        .iter()
        .map(|name| EntryFixture::stored(name.as_bytes(), b""))
        .collect();
    let file = TempArchive::new(&zip_fixture(&entries, b"").bytes);
    let mut snapshot = file.open();
    // Name decoding has separate tests. Use the same resolved spelling in
    // all three projections, including canonical equivalents.
    for (entry, name) in snapshot.entries.iter_mut().zip(names) {
        entry.name.display = (*name).to_owned();
        entry.name.state = NameState::Resolved;
    }
    (file, snapshot)
}

fn index(snapshot: &ArchiveSnapshot, platform: FolderPlatform) -> FolderIndex {
    FolderIndex::build(
        snapshot,
        platform,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap()
}

const ROOT: ItemId = ItemId::ROOT;

#[test]
fn an_explicit_folder_fills_its_implicit_parent_without_losing_children() {
    let entries = [
        EntryFixture::stored(b"Folder/Sub/Second.txt", b"second"),
        EntryFixture::stored(b"Folder/", b""),
        EntryFixture::stored(b"Folder/Sub/First.txt", b"first"),
        EntryFixture::stored(b"Empty/", b""),
    ];
    let file = TempArchive::new(&zip_fixture(&entries, b"").bytes);
    let snapshot = file.open();
    let tree = index(&snapshot, FolderPlatform::Linux);
    let folder = tree.lookup(ROOT, "Folder").unwrap();
    let sub = tree.lookup(folder, "Sub").unwrap();
    let child = tree.lookup(sub, "First.txt").unwrap();
    assert_eq!(tree.children(ROOT).unwrap().len(), 2);
    assert_eq!(tree.children(sub).unwrap()[0], child);
    assert!(tree.children(child).is_none());
    assert_eq!(tree.item(child).unwrap().parent, Some(sub));
    assert_eq!(tree.item(child).unwrap().source, Some(2));
    assert_eq!(tree.item(child).unwrap().size, Some(5));
    assert_eq!(tree.item(folder).unwrap().source, Some(1));
    assert_eq!(tree.item(sub).unwrap().source, None);
    assert_eq!(tree.item(sub).unwrap().kind, EntryKind::Directory);
    assert_eq!(tree.item(ROOT).unwrap().parent, None);
    assert_eq!(tree.for_entry(2), Some(child));
    assert!(tree.for_entry(u64::MAX).is_none());
    assert!(tree.lookup(ROOT, "Folder/Sub").is_none());
    assert_eq!(tree.snapshot_id(), snapshot.id);
    assert_eq!(tree.revision(), snapshot.metadata_revision);
    assert_eq!(
        index(&snapshot, FolderPlatform::Linux).for_entry(2),
        Some(child)
    );
    drop(snapshot);
    assert_eq!(tree.item(child).unwrap().name(), "First.txt");
}

#[test]
fn mac_matches_normalized_text_and_windows_folds_case_without_losing_entries() {
    let (_file, snapshot) = listing(&["München.txt", "mu\u{308}nchen.txt", "München.txt"]);
    let mac = index(&snapshot, FolderPlatform::MacOs);
    let windows = index(&snapshot, FolderPlatform::Windows);
    let linux = index(&snapshot, FolderPlatform::Linux);
    assert_eq!(mac.lookup(ROOT, "Mu\u{308}nchen.txt"), mac.for_entry(0));
    assert_eq!(mac.lookup(ROOT, "münchen.txt"), mac.for_entry(1));
    assert_eq!(mac.lookup(ROOT, "München (1).txt"), mac.for_entry(2));
    assert_eq!(linux.lookup(ROOT, "Mu\u{308}nchen.txt"), None);
    assert_eq!(windows.lookup(ROOT, "MÜNCHEN.TXT"), windows.for_entry(0));
    assert_eq!(
        windows.lookup(ROOT, "münchen (1).TXT"),
        windows.for_entry(1)
    );
    assert_eq!(
        windows.lookup(ROOT, "München (2).txt"),
        windows.for_entry(2)
    );
    for tree in [mac, windows, linux] {
        assert_eq!(tree.children(ROOT).unwrap().len(), 3);
        for id in 0..3 {
            let item = tree.for_entry(id).unwrap();
            let name = tree.item(item).unwrap().name();
            assert_eq!(tree.lookup(ROOT, name), Some(item));
        }
    }
}

#[test]
fn refusal_leaves_no_parent_and_user_limits_never_publish_a_partial_view() {
    let (_file, snapshot) = listing(&["Hidden/../other", "/root", "Docs/Readme"]);
    let platform = FolderPlatform::Linux;
    let tree = index(&snapshot, platform);
    assert_eq!(tree.children(ROOT).unwrap().len(), 1);
    assert_eq!(tree.lookup(ROOT, "Hidden"), None);
    assert_eq!(tree.omissions().len(), 2);
    let mut limits = ExtractionLimits::default();
    let stop = CancellationToken::new();
    limits.max_output_paths = 1;
    assert!(matches!(
        FolderIndex::build(&snapshot, platform, &limits, &stop),
        Err(ArchiveError::LimitExceeded(_))
    ));
    stop.cancel();
    assert!(matches!(
        FolderIndex::build(&snapshot, platform, &limits, &stop),
        Err(ArchiveError::Cancelled)
    ));
}

#[test]
fn windows_replaces_what_it_does_not_allow_and_preserves_every_original_ordinal() {
    let names = [
        "CON.txt",
        "aux",
        "Report: Q1?.txt",
        "pipe|star*.txt",
        "trailing dot.",
        "trailing space ",
        "LPT¹.LOG",
        "control\u{1}.txt",
        "good",
        "good/readme.txt",
        "Good/item.txt",
        "good/FILE.TXT",
        "good/file.txt",
        "good/file (1).txt",
        "Report: Q1*.txt",
        "Report_ Q1_.txt",
    ];
    let (_file, snapshot) = listing(&names);
    let tree = index(&snapshot, FolderPlatform::Windows);
    let shown = [
        "CON_.txt",
        "aux_",
        "Report_ Q1_ (1).txt",
        "pipe_star_.txt",
        "trailing dot_",
        "trailing space_",
        "LPT¹_.LOG",
        "control_.txt",
        "good",
        "good (1)/readme.txt",
        "Good (2)/item.txt",
        "good (1)/FILE.TXT",
        // A name that is shown as it is keeps it.
        "good (1)/file (2).txt",
        "good (1)/file (1).txt",
        "Report_ Q1_ (2).txt",
        "Report_ Q1_.txt",
    ];
    assert!(tree.omissions().is_empty());
    for (n, displayed) in shown.iter().enumerate() {
        let id = displayed
            .split('/')
            .fold(ROOT, |p, k| tree.lookup(p, k).unwrap());
        assert_eq!(tree.for_entry(n as u64), Some(id));
        let item = tree.item(id).unwrap();
        assert_eq!(item.source, Some(n as u64));
        assert_eq!(snapshot.entries[n].name.display, names[n]);
        assert_eq!(
            item.renamed,
            item.name() != names[n].rsplit('/').next().unwrap()
        );
    }
}

#[test]
fn a_folder_gets_its_number_at_the_end_as_an_extraction_gives_it() {
    let (_file, snapshot) = listing(&["v1.2/a", "V1.2/b", "v1.2"]);
    let tree = index(&snapshot, FolderPlatform::Windows);
    for (id, name) in [(0, "v1.2"), (1, "V1.2 (1)"), (2, "v1 (1).2")] {
        assert!(tree.lookup(ROOT, name).is_some(), "{id}: {name}");
    }
}

#[test]
fn many_names_that_are_cut_to_one_take_one_step_each() {
    let started = std::time::Instant::now();
    let name = format!("{}?.txt", "n".repeat(4000));
    let names = vec![&*name; 500];
    let (_file, snapshot) = listing(&names);
    let tree = index(&snapshot, FolderPlatform::Windows);
    assert_eq!(tree.children(ROOT).unwrap().len(), names.len());
    assert!(started.elapsed().as_secs() < 40);
}

#[test]
fn a_long_unicode_stem_stays_unique_and_the_suffix_fits() {
    let original = format!("{}.txt", "頁".repeat(83));
    let longer = format!("{}.txt", "頁".repeat(114));
    let (_file, snapshot) = listing(&[&original, &original, &longer, &longer]);
    let tree = index(&snapshot, FolderPlatform::Windows);
    assert_eq!(tree.children(ROOT).unwrap().len(), 4);
    for id in 0..4 {
        let key = tree.for_entry(id).unwrap();
        let name = tree.item(key).unwrap().name();
        assert!(name.len() <= 255 && name.starts_with('頁') && name.ends_with(".txt"));
        assert_eq!(tree.lookup(ROOT, name), Some(key));
    }
}

#[test]
fn a_stale_name_or_an_unsafe_prefix_makes_no_visible_parent() {
    let (_file, mut snapshot) = listing(&[
        "ghost/invalid",
        "Hidden/../other",
        "empty//part",
        "dot/./leaf",
        "/absolute",
        "C:/first",
        "a\0b",
        "good",
        "stale/entry",
    ]);
    snapshot.entries[0].name.state = NameState::Invalid;
    snapshot.entries[8].name.state = NameState::Provisional;
    for os in [
        FolderPlatform::MacOs,
        FolderPlatform::Windows,
        FolderPlatform::Linux,
    ] {
        let tree = index(&snapshot, os);
        assert_eq!(tree.children(ROOT).unwrap(), &[tree.for_entry(7).unwrap()]);
        assert_eq!(tree.omissions().len(), 8);
        assert_eq!(tree.omissions()[0], (0, Omission::UnresolvedName));
        assert_eq!(tree.omissions()[1], (1, Omission::UnsafePath));
        assert!(tree.item(ItemId::new(usize::MAX).unwrap()).is_none());
        assert!(ItemId::new(0).is_none());
        for component in ["", "/", ".", "..", "good/"] {
            assert!(tree.lookup(ROOT, component).is_none());
        }
    }
}

#[test]
fn name_and_stream_budgets_are_honored_before_returning_an_index() {
    let (_file, mut snapshot) = listing(&["Dir/File", "Dir"]);
    let mut limits = ExtractionLimits {
        max_plan_bytes: 13,
        ..ExtractionLimits::default()
    };
    let cancel = CancellationToken::new();
    let make = |limits: &ExtractionLimits| {
        FolderIndex::build(&snapshot, FolderPlatform::MacOs, limits, &cancel)
    };
    assert!(matches!(make(&limits), Err(ArchiveError::LimitExceeded(_))));
    limits.max_plan_bytes = 256;
    limits.stream.max_entries = 1;
    assert!(matches!(make(&limits), Err(ArchiveError::LimitExceeded(_))));
    limits.stream.max_entries = 2;
    let tree = make(&limits).unwrap();
    assert_eq!(tree.children(ROOT).unwrap().len(), 2);
    snapshot.entries[0].id = u64::MAX;
    assert!(matches!(
        FolderIndex::build(&snapshot, FolderPlatform::MacOs, &limits, &cancel),
        Err(ArchiveError::InvalidArchive(_))
    ));
}

fn symbolic(entry: &mut ArchiveEntry, target: &str) {
    entry.kind = EntryKind::Symlink;
    entry.link = Some(EntryLink::Symbolic {
        target: Some(target.to_owned()),
        directory: None,
        junction: false,
    });
}

#[test]
fn a_link_never_selects_an_alias_created_by_the_projection() {
    // The target named "Read (1)" is absent from the source. It only
    // exists as the disambiguated name of the second Read.
    let (_file, mut snapshot) = listing(&[
        "links/ok",
        "Read",
        "Read",
        "lost/alias",
        "missing/dangling",
        "nested/escape",
        "hidden/after-name",
        "hidden/through",
        "Docs/Guide",
    ]);
    for (n, target) in [
        (0, "../Docs/Guide"),
        (3, "../Read (1)"),
        (4, "../Absent"),
        (5, "../../outside"),
        (6, "target/../file"),
        (7, "../links/ok"),
    ] {
        symbolic(&mut snapshot.entries[n], target);
    }
    for os in [FolderPlatform::Linux, FolderPlatform::MacOs] {
        let tree = index(&snapshot, os);
        assert_eq!(
            tree.item(tree.for_entry(0).unwrap()).unwrap().link_target(),
            Some("../Docs/Guide")
        );
        for n in 3..=7 {
            assert!(tree.for_entry(n).is_none(), "unexpected link {n}");
            assert!(tree.omissions().contains(&(n, Omission::UnsupportedLink)));
        }
        for parent in ["lost", "missing", "nested", "hidden"] {
            assert_eq!(
                tree.lookup(ROOT, parent),
                None,
                "unexpected directory {parent}"
            );
        }
    }
    let tree = index(&snapshot, FolderPlatform::Windows);
    assert_eq!(tree.for_entry(0), None);
    assert_eq!(tree.lookup(ROOT, "links"), None);
}

#[test]
fn links_share_payload_identity_and_lock_state_but_do_not_inherit_write_permissions() {
    let (_file, mut snapshot) =
        listing(&["Original", "Hard", "Again", "Forward", "Device", "NoSize"]);
    snapshot.entries[0].container.size = Some(919);
    snapshot.entries[0].encrypted = true;
    snapshot.entries[0].posix_permissions = Some(0o6777);
    snapshot.entries[1].link = Some(EntryLink::HardLink { source: 0 });
    snapshot.entries[2].link = Some(EntryLink::Copy { source: 1 });
    snapshot.entries[3].link = Some(EntryLink::HardLink { source: 4 });
    snapshot.entries[4].kind = EntryKind::Special;
    snapshot.entries[5].container.size = None;
    let tree = index(&snapshot, FolderPlatform::Linux);
    for id in 0..=2 {
        let item = tree.item(tree.for_entry(id).unwrap()).unwrap();
        assert_eq!(item.size, Some(919));
        assert_eq!(item.data_entry, Some(0));
        assert_eq!(item.source, Some(id));
        assert!(item.encrypted);
    }
    assert_eq!(
        tree.item(tree.for_entry(0).unwrap()).unwrap().mode,
        Some(0o555)
    );
    assert_eq!(tree.item(tree.for_entry(5).unwrap()).unwrap().size, None);
    assert_eq!(
        tree.omissions(),
        &[(3, Omission::UnsupportedLink), (4, Omission::SpecialFile)]
    );
}

#[test]
fn a_link_to_a_unique_mac_spelling_resolves_but_collisions_are_ambiguous() {
    let (_file, mut snapshot) = listing(&[
        "shortcut",
        "José",
        "Cafe\u{301}",
        "Café",
        "other",
        "dup",
        "dup",
        "duplicate",
    ]);
    symbolic(&mut snapshot.entries[0], "Jose\u{301}");
    symbolic(&mut snapshot.entries[4], "Café");
    symbolic(&mut snapshot.entries[7], "dup");
    let mac = index(&snapshot, FolderPlatform::MacOs);
    assert_eq!(
        mac.item(mac.for_entry(0).unwrap()).unwrap().link_target(),
        Some("Jose\u{301}")
    );
    assert!(mac.for_entry(4).is_none());
    assert!(mac.for_entry(7).is_none());
    let linux = index(&snapshot, FolderPlatform::Linux);
    assert!(linux.for_entry(0).is_none());
    assert_eq!(
        linux
            .item(linux.for_entry(4).unwrap())
            .unwrap()
            .link_target(),
        Some("Café")
    );
    assert!(linux.for_entry(7).is_none());
}

#[test]
fn the_folder_index_time_budget_includes_the_initial_listing_pass() {
    let (_file, snapshot) = listing(&["Directory/text"]);
    let mut limits = ExtractionLimits::default();
    limits.stream.operation_timeout = std::time::Duration::ZERO;
    assert!(matches!(
        FolderIndex::build(
            &snapshot,
            FolderPlatform::Linux,
            &limits,
            &CancellationToken::new()
        ),
        Err(ArchiveError::LimitExceeded(_))
    ));
}

#[test]
fn a_link_never_borrows_a_sibling_from_a_different_normalized_parent() {
    let (_file, mut snapshot) = listing(&["Café/a", "Cafe\u{301}/link"]);
    symbolic(&mut snapshot.entries[1], "a");
    let tree = index(&snapshot, FolderPlatform::MacOs);
    assert_eq!(tree.for_entry(1), None);
    assert_eq!(tree.omissions(), &[(1, Omission::UnsupportedLink)]);
    assert_eq!(tree.children(ROOT).unwrap().len(), 1);
    assert_eq!(tree.lookup(ROOT, "Café (1)"), None);
}

#[test]
fn all_link_names_contribute_to_ambiguity_before_resolving_any_target() {
    for reversed in [false, true] {
        let (first, second) = if reversed {
            ("f", "shortcut")
        } else {
            ("shortcut", "f")
        };
        let (_file, mut snapshot) = listing(&["f", "g", first, second]);
        let shortcut = if reversed { 3 } else { 2 };
        symbolic(&mut snapshot.entries[shortcut], "f");
        symbolic(&mut snapshot.entries[5 - shortcut], "g");
        for platform in [FolderPlatform::MacOs, FolderPlatform::Linux] {
            let tree = index(&snapshot, platform);
            assert_eq!(tree.for_entry(shortcut as u64), None);
            assert_eq!(tree.lookup(ROOT, "shortcut"), None);
            assert_eq!(
                tree.lookup(ROOT, "f (1)"),
                tree.for_entry((5 - shortcut) as u64)
            );
            assert_eq!(tree.children(ROOT).unwrap().len(), 3);
        }
    }
}

#[test]
fn a_target_with_a_directory_suffix_requires_an_actual_directory() {
    let (_file, mut snapshot) = listing(&["f", "dir/", "s1", "s2", "s3", "s4"]);
    for (n, target) in ["f/", "f/.", "dir/", "dir/."].into_iter().enumerate() {
        symbolic(&mut snapshot.entries[2 + n], target);
    }
    for platform in [FolderPlatform::MacOs, FolderPlatform::Linux] {
        let tree = index(&snapshot, platform);
        assert_eq!(
            tree.omissions(),
            &[
                (2, Omission::UnsupportedLink),
                (3, Omission::UnsupportedLink)
            ]
        );
        assert!(tree.for_entry(4).is_some());
        assert!(tree.for_entry(5).is_some());
    }
}

#[test]
fn a_symbolic_target_cannot_depend_on_a_parent_created_only_by_another_link() {
    for reversed in [false, true] {
        let (first, second) = if reversed {
            ("shortcut", "links/l")
        } else {
            ("links/l", "shortcut")
        };
        let (_file, mut snapshot) = listing(&["f", first, second]);
        let shortcut = if reversed { 1 } else { 2 };
        symbolic(&mut snapshot.entries[shortcut], "links");
        symbolic(&mut snapshot.entries[3 - shortcut], "../f");
        let tree = index(&snapshot, FolderPlatform::Linux);
        assert_eq!(tree.lookup(ROOT, "shortcut"), None);
        assert!(tree.for_entry((3 - shortcut) as u64).is_some());
    }
}
