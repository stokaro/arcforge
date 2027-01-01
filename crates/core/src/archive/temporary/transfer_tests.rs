//! Transfer folders between windows (#55).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::*;
use crate::archive::temporary::Session;

static NEXT: AtomicU64 = AtomicU64::new(0);

/// A recovery root of its own for one test, removed afterwards.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let path = fs::canonicalize(std::env::temp_dir())
            .unwrap()
            .join(format!(
                "arcforge-transfer-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn session(&self) -> Arc<Session> {
        Session::start(&self.0.join("root")).unwrap()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A transfer of `Docs/a.txt` and `Docs/sub/b.txt` cut from `a.zip`, with
/// `Docs` extracted and published.
fn published(session: &Arc<Session>, text: &str, cut: bool) -> (Outgoing, Vec<PathBuf>) {
    let outgoing = Outgoing::create(
        session,
        clipboard_key(text),
        cut,
        "a.zip",
        Sensitivity::Ordinary,
    )
    .unwrap();
    let items = outgoing.items_path();
    fs::create_dir_all(items.join("Docs/sub")).unwrap();
    fs::write(items.join("Docs/a.txt"), b"alpha").unwrap();
    fs::write(items.join("Docs/sub/b.txt"), b"beta").unwrap();
    let paths = outgoing
        .publish(&["Docs".to_owned(), "missing.txt".to_owned()], &[])
        .unwrap();
    (outgoing, paths)
}

#[test]
fn a_published_transfer_lists_only_the_items_that_exist() {
    let scratch = Scratch::new();
    let session = scratch.session();
    let (outgoing, paths) = published(&session, "Docs", false);
    assert_eq!(paths, vec![outgoing.items_path().join("Docs")]);
}

#[cfg(target_os = "macos")]
#[test]
fn move_authority_ends_on_withdrawal_even_when_finder_keeps_the_files() {
    let scratch = Scratch::new();
    let source = scratch.session();
    let target = scratch.session();
    let (outgoing, paths) = published(&source, "Docs", true);
    let imported = import(&target, &paths, &CancellationToken::new())
        .unwrap()
        .unwrap();
    let saved = BTreeSet::from(["Docs/a.txt".to_owned()]);
    assert!(
        imported.tickets[0]
            .ticket
            .report_moved("new.zip", &saved)
            .unwrap()
    );
    outgoing.withdraw();
    assert_eq!(outgoing.moved().unwrap(), None);
    assert_eq!(fs::read(paths[0].join("a.txt")).unwrap(), b"alpha");
    assert!(outgoing.published.lock().unwrap().is_none());
}

#[cfg(target_os = "macos")]
#[test]
fn two_pastes_must_report_the_items_each_one_actually_read() {
    let scratch = Scratch::new();
    let source = scratch.session();
    let target = scratch.session();
    let (outgoing, paths) = published(&source, "Docs", true);
    let mut first = import(&target, &paths, &CancellationToken::new())
        .unwrap()
        .unwrap();
    fs::write(paths[0].join("sub/b.txt"), b"edit").unwrap();
    let second = import(&target, &paths, &CancellationToken::new())
        .unwrap()
        .unwrap();
    let one = &mut first.tickets[0].ticket;
    let two = &second.tickets[0].ticket;
    let mut saved = BTreeSet::from(["Docs/a.txt".to_owned()]);
    let more = BTreeSet::from(["Docs/sub/b.txt".to_owned()]);
    one.include_paste(two, &more);
    saved.extend(more);
    assert!(one.report_moved("new.zip", &saved).unwrap());
    assert!(outgoing.moved().unwrap().unwrap().paths.is_empty());
}

#[cfg(target_os = "macos")]
#[test]
fn a_private_copy_changed_before_its_first_stamp_cannot_authorize_removal() {
    let scratch = Scratch::new();
    let source = scratch.session();
    let target = scratch.session();
    let (_outgoing, paths) = published(&source, "Docs", true);
    let mut imported = import(&target, &paths, &CancellationToken::new())
        .unwrap()
        .unwrap();
    let copy = imported.sources[0].join("a.txt");
    // Model a writer changing a prefix before the recipient observes
    // the completed file. Both the review and the final stamp agree.
    fs::write(&copy, b"other").unwrap();
    let mut input = StagedInput::new_for_test(copy.clone());
    imported.copies.stamps.get_mut(&copy).unwrap().stamp = input.stamp;
    imported.check_copies([&mut input]).unwrap();
    let result =
        crate::archive::provider::copy_verified(&input, &CancellationToken::new(), |_| Ok(()));
    assert!(matches!(result, Err(ArchiveError::InputUnavailable { .. })));
}

#[cfg(target_os = "macos")]
#[test]
fn the_add_review_must_observe_the_copy_that_paste_created() {
    let scratch = Scratch::new();
    let source = scratch.session();
    let target = scratch.session();
    let (_outgoing, paths) = published(&source, "Docs", true);
    let imported = import(&target, &paths, &CancellationToken::new())
        .unwrap()
        .unwrap();
    let copy = imported.sources[0].join("a.txt");
    let mut good = StagedInput::new_for_test(copy.clone());
    imported.check_copies([&mut good]).unwrap();
    assert_eq!(
        good.expected_sha256().copied(),
        Some(Sha256::digest(b"alpha").into())
    );
    fs::write(&copy, b"other").unwrap();
    let mut changed = StagedInput::new_for_test(copy);
    assert!(imported.check_copies([&mut changed]).is_err());
}

#[cfg(target_os = "macos")]
#[test]
fn restoring_the_original_clipboard_after_a_paste_cannot_move_another_file() {
    let scratch = Scratch::new();
    let source = scratch.session();
    let target = scratch.session();
    let (outgoing, paths) = published(&source, "Docs", true);
    let original = scratch.0.join("original");
    fs::rename(outgoing.items_path(), &original).unwrap();
    fs::create_dir_all(&paths[0]).unwrap();
    fs::write(paths[0].join("a.txt"), b"other").unwrap();
    let imported = import(&target, &paths, &CancellationToken::new())
        .unwrap()
        .unwrap();
    fs::rename(outgoing.items_path(), scratch.0.join("other")).unwrap();
    fs::rename(original, outgoing.items_path()).unwrap();
    let saved = BTreeSet::from(["Docs/a.txt".to_owned()]);
    assert!(
        imported.tickets[0]
            .ticket
            .report_moved("new.zip", &saved)
            .unwrap()
    );
    assert!(outgoing.moved().unwrap().unwrap().paths.is_empty());
}

#[cfg(target_os = "macos")]
#[test]
fn a_receipt_from_another_cut_cannot_remove_the_same_names() {
    let scratch = Scratch::new();
    let source = scratch.session();
    let target = scratch.session();
    let (one, paths) = published(&source, "Docs", true);
    let (two, _) = published(&source, "Docs", true);
    let imported = import(&target, &paths, &CancellationToken::new())
        .unwrap()
        .unwrap();
    let saved = BTreeSet::from(["Docs/a.txt".to_owned()]);
    assert!(
        imported.tickets[0]
            .ticket
            .report_moved("new.zip", &saved)
            .unwrap()
    );
    assert_eq!(one.moved().unwrap().unwrap().paths, saved);
    fs::copy(one.path().join(MOVED), two.path().join(MOVED)).unwrap();
    assert_eq!(two.moved().unwrap(), None);
}

#[cfg(target_os = "macos")]
#[test]
fn a_changed_clipboard_file_does_not_authorize_a_cut() {
    for replace in [false, true] {
        let scratch = Scratch::new();
        let source = scratch.session();
        let target = scratch.session();
        let (outgoing, paths) = published(&source, "Docs", true);
        let item = paths[0].join("sub/b.txt");
        let modified = fs::metadata(&item).unwrap().modified().unwrap();
        if replace {
            fs::rename(&item, scratch.0.join("original")).unwrap();
        }
        fs::write(&item, b"edit").unwrap();
        fs::File::options()
            .write(true)
            .open(&item)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        let imported = import(&target, &paths, &CancellationToken::new())
            .unwrap()
            .unwrap();
        let copy = &imported.sources[0];
        assert_eq!(fs::read(copy.join("sub/b.txt")).unwrap(), b"edit");
        let ticket = &imported.tickets[0];
        let saved = ticket.saved([
            (copy.join("a.txt").as_path(), false),
            (copy.join("sub/b.txt").as_path(), false),
        ]);
        assert!(ticket.ticket.report_moved("new.zip", &saved).unwrap());
        let moved = outgoing.moved().unwrap().unwrap();
        assert!(
            moved.paths.is_empty(),
            "A stale cut must stay a copy: {moved:?}"
        );
    }
}

#[test]
fn another_window_finds_a_transfer_by_its_clipboard_text_and_never_by_names() {
    let scratch = Scratch::new();
    let source = scratch.session();
    let target = scratch.session();
    let (outgoing, _) = published(&source, "Docs\r\nnotes.txt", true);
    let record = fs::read_to_string(outgoing.path().join(TICKET)).unwrap();
    assert!(!record.contains("Docs"), "{record}");

    let ticket = Ticket::find_by_key(&target, &clipboard_key("Docs\nnotes.txt")).unwrap();
    assert!(!ticket.own());
    assert!(ticket.cut());
    assert_eq!(ticket.archive(), "a.zip");
    assert!(Ticket::find_by_key(&target, &clipboard_key("other")).is_none());
}

#[test]
fn a_window_waits_for_the_items_and_asks_the_source_for_them() {
    let scratch = Scratch::new();
    let source = scratch.session();
    let target = scratch.session();
    let outgoing = Outgoing::create(
        &source,
        clipboard_key("Docs"),
        false,
        "a.zip",
        Sensitivity::Ordinary,
    )
    .unwrap();
    let ticket = Ticket::find_by_key(&target, &clipboard_key("Docs")).unwrap();
    assert_eq!(ticket.state(), TicketState::Pending);
    assert!(!outgoing.wanted());

    std::thread::scope(|scope| {
        let waiting = scope.spawn(|| ticket.wait_ready(&CancellationToken::new()));
        while !outgoing.wanted() {
            std::thread::yield_now();
        }
        fs::create_dir_all(outgoing.items_path().join("Docs")).unwrap();
        outgoing.publish(&["Docs".to_owned()], &[]).unwrap();
        assert_eq!(
            waiting.join().unwrap().unwrap(),
            vec![outgoing.items_path().join("Docs")]
        );
    });
}

#[test]
fn waiting_ends_with_the_reason_or_when_the_source_is_gone() {
    let scratch = Scratch::new();
    let source = scratch.session();
    let target = scratch.session();
    let outgoing = Outgoing::create(
        &source,
        clipboard_key("Docs"),
        false,
        "a.zip",
        Sensitivity::Ordinary,
    )
    .unwrap();
    let ticket = Ticket::find_by_key(&target, &clipboard_key("Docs")).unwrap();
    outgoing.fail("the disk is full").unwrap();
    assert_eq!(
        ticket.wait_ready(&CancellationToken::new()).unwrap_err(),
        ArchiveError::Io("the disk is full".into())
    );
    drop(outgoing);
    assert_eq!(ticket.state(), TicketState::Gone);

    let outgoing = Outgoing::create(
        &source,
        clipboard_key("Again"),
        false,
        "a.zip",
        Sensitivity::Ordinary,
    )
    .unwrap();
    let ticket = Ticket::find_by_key(&target, &clipboard_key("Again")).unwrap();
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert_eq!(
        ticket.wait_ready(&cancel).unwrap_err(),
        ArchiveError::Cancelled
    );
    drop(outgoing);
}

#[test]
fn a_transfer_of_a_session_whose_process_ended_is_not_found() {
    let scratch = Scratch::new();
    let source = scratch.session();
    let target = scratch.session();
    let (outgoing, _) = published(&source, "Docs", false);
    // The lock of an ended process can be taken.
    let lock = fs::OpenOptions::new()
        .read(true)
        .open(source.path().join(LOCK_FILE))
        .unwrap();
    // This process holds it for the source session, so release that one
    // the way an ended process does.
    source.release_lock_for_test();
    assert!(lock.try_lock().is_ok());
    drop(lock);
    assert!(Ticket::find_by_key(&target, &clipboard_key("Docs")).is_none());
    drop(outgoing);
}

#[test]
fn pasted_items_are_copied_into_the_target_session_and_keep_their_data() {
    let scratch = Scratch::new();
    let source = scratch.session();
    let target = scratch.session();
    let (outgoing, paths) = published(&source, "Docs", true);
    // The archive stores the time the extraction gave each item, also to
    // one the archive made read-only.
    let extracted = outgoing.items_path().join("Docs/a.txt");
    let read_only = outgoing.items_path().join("Docs/sub/b.txt");
    let time = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_500_000_000);
    for item in [&extracted, &read_only] {
        fs::File::options()
            .write(true)
            .open(item)
            .unwrap()
            .set_modified(time)
            .unwrap();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(&read_only, fs::Permissions::from_mode(0o444)).unwrap();
    }
    let unrelated = scratch.0.join("plain.txt");
    fs::write(&unrelated, b"plain").unwrap();
    let mut sources = paths.clone();
    sources.push(unrelated.clone());

    let imported = import(&target, &sources, &CancellationToken::new())
        .unwrap()
        .unwrap();
    assert!(imported.folder.path().starts_with(target.path()));
    assert_eq!(imported.sources.len(), 2);
    assert_eq!(imported.sources[1], unrelated);
    let copy = &imported.sources[0];
    assert!(copy.starts_with(imported.folder.path()));
    assert_eq!(copy.file_name().unwrap(), "Docs");
    assert_eq!(fs::read(copy.join("a.txt")).unwrap(), b"alpha");
    assert_eq!(fs::read(copy.join("sub/b.txt")).unwrap(), b"beta");
    assert_eq!(imported.tickets.len(), 1);
    assert!(imported.tickets[0].moving);
    let copied = fs::metadata(copy.join("a.txt")).unwrap();
    assert_eq!(copied.modified().unwrap(), time);
    let copied_read_only = fs::metadata(copy.join("sub/b.txt")).unwrap();
    assert_eq!(copied_read_only.modified().unwrap(), time);
    #[cfg(unix)]
    assert!(copied_read_only.permissions().readonly());
    // A file of the target's own, not another name of the source's.
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let extracted = fs::metadata(&extracted).unwrap();
        assert_ne!(copied.ino(), extracted.ino());
        assert_eq!(copied.nlink(), 1);
    }

    // The source going away leaves the target's copies.
    drop(outgoing);
    assert_eq!(fs::read(copy.join("a.txt")).unwrap(), b"alpha");
}

/// What a save of `item` reads, when `during` runs after the save opened
/// it and before it checked the file again at its end.
fn save_reads(item: &Path, during: impl FnOnce()) -> Result<Vec<u8>, crate::archive::ArchiveError> {
    let input = crate::archive::StagedInput::new_for_test(item.to_path_buf());
    let mut during = Some(during);
    let mut read = Vec::new();
    crate::archive::provider::copy_verified(&input, &CancellationToken::new(), |chunk| {
        if let Some(during) = during.take() {
            during();
        }
        read.extend_from_slice(chunk);
        Ok(())
    })?;
    Ok(read)
}

#[test]
fn the_source_going_away_while_a_save_reads_a_pasted_item_changes_nothing() {
    let scratch = Scratch::new();
    let source = scratch.session();
    let target = scratch.session();
    let (outgoing, paths) = published(&source, "Docs", false);
    let imported = import(&target, &paths, &CancellationToken::new())
        .unwrap()
        .unwrap();
    let item = imported.sources[0].join("a.txt");

    // The source window closes, and its transfer folder goes, while the
    // target's save reads the item.
    let source_folder = outgoing.path().to_path_buf();
    let read = save_reads(&item, || drop(outgoing)).unwrap();
    assert_eq!(read, b"alpha");
    assert!(!source_folder.exists());
}

#[test]
fn another_paste_of_the_same_items_while_a_save_reads_them_changes_nothing() {
    let scratch = Scratch::new();
    let source = scratch.session();
    let target = scratch.session();
    let (_outgoing, paths) = published(&source, "Docs", false);
    let first = import(&target, &paths, &CancellationToken::new())
        .unwrap()
        .unwrap();
    let item = first.sources[0].join("sub/b.txt");

    // A third window pastes the items, and then discards its paste, while
    // the first target's save reads them.
    let read = save_reads(&item, || {
        let second = import(&target, &paths, &CancellationToken::new())
            .unwrap()
            .unwrap();
        drop(second);
    })
    .unwrap();
    assert_eq!(read, b"beta");
}

#[test]
fn edits_to_a_clipboard_file_do_not_change_a_pending_paste() {
    let scratch = Scratch::new();
    let source = scratch.session();
    let target = scratch.session();
    let (outgoing, paths) = published(&source, "Docs", false);
    let imported = import(&target, &paths, &CancellationToken::new())
        .unwrap()
        .unwrap();
    let pasted = imported.sources[0].join("a.txt");

    fs::write(outgoing.items_path().join("Docs/a.txt"), b"newer").unwrap();
    assert_eq!(save_reads(&pasted, || {}).unwrap(), b"alpha");

    // A real change to the target's own input must still stop the save.
    let input = crate::archive::StagedInput::new_for_test(pasted.clone());
    fs::write(&pasted, b"changed").unwrap();
    let result =
        crate::archive::provider::copy_verified(&input, &CancellationToken::new(), |_| Ok(()));
    assert!(matches!(result, Err(ArchiveError::InputUnavailable { .. })));
}

#[test]
fn sources_outside_any_transfer_are_not_imported() {
    let scratch = Scratch::new();
    let target = scratch.session();
    let plain = scratch.0.join("plain.txt");
    fs::write(&plain, b"plain").unwrap();
    assert!(
        import(&target, &[plain], &CancellationToken::new())
            .unwrap()
            .is_none()
    );
}

#[test]
fn the_saved_paths_of_a_transfer_map_back_to_its_items() {
    let scratch = Scratch::new();
    let source = scratch.session();
    let target = scratch.session();
    let (_outgoing, paths) = published(&source, "Docs", true);
    let imported = import(&target, &paths, &CancellationToken::new())
        .unwrap()
        .unwrap();
    let copy = &imported.sources[0];
    let other = scratch.0.join("plain.txt");
    let saved = imported.tickets[0].saved([
        (copy.as_path(), true),
        (copy.join("a.txt").as_path(), false),
        (other.as_path(), false),
    ]);
    assert_eq!(
        saved,
        BTreeSet::from(["Docs/".to_owned(), "Docs/a.txt".to_owned()])
    );
}

#[test]
fn cancel_during_a_paste_stops_before_the_next_chunk() {
    let scratch = Scratch::new();
    let item = scratch.0.join("large.bin");
    fs::write(&item, vec![b'x'; 512 * 1024]).unwrap();
    let input = StagedInput::new_for_test(item);
    let cancel = CancellationToken::new();
    let mut written = 0;
    let result = copy_contents(&input, &cancel, |chunk| {
        written += chunk.len() as u64;
        cancel.cancel();
        Ok(())
    });
    assert!(matches!(result, Err(ArchiveError::Cancelled)));
    assert!(written > 0 && written < input.size);
}

// On Windows Save's reader denies concurrent writes to the open file.
#[cfg(unix)]
#[test]
fn a_clipboard_file_edited_mid_paste_cannot_be_reported_as_moved() {
    for truncate in [true, false] {
        let scratch = Scratch::new();
        let source = scratch.session();
        let (outgoing, paths) = published(&source, "Docs", true);
        let item = paths[0].join("a.txt");
        fs::write(&item, vec![b'a'; 512 * 1024]).unwrap();
        let input = StagedInput::new_for_test(item.clone());
        let mut edited = false;
        let result = copy_contents(&input, &CancellationToken::new(), |_| {
            if !edited {
                use std::io::Write as _;
                let mut file = fs::File::options()
                    .write(true)
                    .truncate(truncate)
                    .open(&item)?;
                file.write_all(b"edit")?;
                file.set_modified(
                    std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_500_000_000),
                )?;
                edited = true;
            }
            Ok(())
        });
        assert!(edited);
        assert!(matches!(result, Err(ArchiveError::InputUnavailable { .. })));
        assert_eq!(outgoing.moved().unwrap(), None);
    }
}

#[test]
fn a_cut_that_would_use_the_disk_reserve_leaves_no_copy_or_move() {
    let scratch = Scratch::new();
    let source = scratch.session();
    let target = scratch.session();
    let (outgoing, paths) = published(&source, "Docs", true);
    let _full = crate::archive::free_space::test_space::set(crate::archive::FREE_SPACE_RESERVE + 1);
    assert!(matches!(
        import(&target, &paths, &CancellationToken::new()),
        Err(ArchiveError::InsufficientSpace { .. })
    ));
    assert_eq!(outgoing.moved().unwrap(), None);
    assert_eq!(fs::read(paths[0].join("a.txt")).unwrap(), b"alpha");
    assert!(!fs::read_dir(target.path()).unwrap().any(|entry| {
        entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with("work-")
    }));
}

#[test]
fn a_cut_moves_only_while_its_source_takes_the_items() {
    let scratch = Scratch::new();
    let source = scratch.session();
    let target = scratch.session();
    let (outgoing, paths) = published(&source, "Docs", true);
    let imported = import(&target, &paths, &CancellationToken::new())
        .unwrap()
        .unwrap();
    let ticket = &imported.tickets[0].ticket;
    let saved = BTreeSet::from(["Docs/a.txt".to_owned()]);
    assert!(ticket.report_moved("b.zip", &saved).unwrap());
    assert_eq!(
        outgoing.moved().unwrap(),
        Some(Moved {
            archive: "b.zip".into(),
            paths: saved.clone(),
        })
    );

    outgoing.withdraw();
    assert!(!ticket.live());
    assert!(!ticket.report_moved("b.zip", &saved).unwrap());
}

#[test]
fn a_copy_is_never_live_and_reports_no_move() {
    let scratch = Scratch::new();
    let source = scratch.session();
    let target = scratch.session();
    let (outgoing, paths) = published(&source, "Docs", false);
    let imported = import(&target, &paths, &CancellationToken::new())
        .unwrap()
        .unwrap();
    assert!(!imported.tickets[0].moving);
    assert!(
        !imported.tickets[0]
            .ticket
            .report_moved("b.zip", &BTreeSet::new())
            .unwrap()
    );
    assert_eq!(outgoing.moved().unwrap(), None);
}

#[test]
fn a_sensitive_transfer_is_imported_into_a_sensitive_folder() {
    let scratch = Scratch::new();
    let source = scratch.session();
    let target = scratch.session();
    let outgoing = Outgoing::create(
        &source,
        clipboard_key("secret"),
        false,
        "a.zip",
        Sensitivity::Sensitive,
    )
    .unwrap();
    fs::create_dir_all(outgoing.items_path()).unwrap();
    fs::write(outgoing.items_path().join("s.txt"), b"s").unwrap();
    let paths = outgoing.publish(&["s.txt".to_owned()], &[]).unwrap();
    let imported = import(&target, &paths, &CancellationToken::new())
        .unwrap()
        .unwrap();
    assert_eq!(imported.folder.sensitivity(), Sensitivity::Sensitive);
}

#[test]
fn a_path_inside_a_transfer_but_not_below_its_items_is_not_a_transfer_item() {
    let scratch = Scratch::new();
    let source = scratch.session();
    let (outgoing, _) = published(&source, "Docs", false);
    assert!(Ticket::of_path(&source, &outgoing.path().join(TICKET)).is_none());
    assert!(Ticket::of_path(&source, &outgoing.items_path()).is_none());
    let (ticket, item) =
        Ticket::of_path(&source, &outgoing.items_path().join("Docs").join("a.txt")).unwrap();
    assert!(ticket.own());
    assert_eq!(item, "Docs/a.txt");
}

#[test]
fn recorded_paths_never_leave_the_items_folder() {
    assert_eq!(
        relative_path("Docs/a.txt"),
        Some(Path::new("Docs").join("a.txt"))
    );
    assert_eq!(relative_path("../a.txt"), None);
    assert_eq!(relative_path("Docs/../../a.txt"), None);
    assert_eq!(relative_path(""), None);
    assert_eq!(relative_path("a\0b"), None);
}

#[cfg(unix)]
#[test]
fn a_link_among_the_items_is_copied_as_a_link() {
    let scratch = Scratch::new();
    let source = scratch.session();
    let target = scratch.session();
    let outgoing = Outgoing::create(
        &source,
        clipboard_key("link"),
        false,
        "a.zip",
        Sensitivity::Ordinary,
    )
    .unwrap();
    let items = outgoing.items_path();
    fs::create_dir_all(items.join("Docs")).unwrap();
    std::os::unix::fs::symlink("/etc/passwd", items.join("Docs/link")).unwrap();
    let paths = outgoing.publish(&["Docs".to_owned()], &[]).unwrap();
    let imported = import(&target, &paths, &CancellationToken::new())
        .unwrap()
        .unwrap();
    let link = imported.sources[0].join("link");
    assert!(
        fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::read_link(&link).unwrap(), Path::new("/etc/passwd"));
}

#[test]
fn windows_paths_lose_the_verbatim_prefix_as_file_managers_spell_them() {
    use crate::archive::temporary::plain_path;
    assert_eq!(
        plain_path(Path::new(r"\\?\C:\Temp\arcforge-1\x.txt")),
        Some(PathBuf::from(r"C:\Temp\arcforge-1\x.txt"))
    );
    assert_eq!(
        plain_path(Path::new(r"\\?\UNC\server\share\arcforge-1")),
        Some(PathBuf::from(r"\\server\share\arcforge-1"))
    );
    assert_eq!(plain_path(Path::new(r"\\?\Volume{1}\x")), None);
    assert_eq!(plain_path(Path::new("/tmp/arcforge-1")), None);
}
