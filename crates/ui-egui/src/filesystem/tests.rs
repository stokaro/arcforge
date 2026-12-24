use super::*;
use std::sync::atomic::AtomicU64;
use std::time::{SystemTime, UNIX_EPOCH};

struct TemporaryDirectory(PathBuf);

impl TemporaryDirectory {
    fn new() -> Self {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "arcforge-filesystem-{}-{stamp}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&path).expect("isolated fixture directory");
        Self(path)
    }
}

impl Drop for TemporaryDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn scan(path: &Path, limits: ScanLimits) -> DirectoryListing {
    scan_with_hidden(path, limits, false)
}

fn scan_with_hidden(path: &Path, limits: ScanLimits, show_hidden: bool) -> DirectoryListing {
    scan_directory(
        path,
        7,
        limits,
        Show {
            hidden: show_hidden,
            every_volume: true,
            ..Show::default()
        },
        &AtomicBool::new(false),
        &AtomicBool::new(false),
        || fs::read_dir(path),
    )
}

fn labels(listing: &DirectoryListing) -> Vec<&str> {
    listing
        .entries
        .iter()
        .map(|entry| entry.label.as_str())
        .collect()
}

fn browser_channels() -> (
    FilesystemBrowser,
    Receiver<Request>,
    SyncSender<Reply>,
    Receiver<WatchSet>,
) {
    let (requests, incoming) = mpsc::sync_channel(1);
    let (outgoing, replies) = mpsc::sync_channel(1);
    let (watches, watch_updates) = mpsc::channel();
    (
        FilesystemBrowser {
            roots: Roots::default(),
            system_places: Vec::new(),
            custom_places: Vec::new(),
            roots_pending: true,
            worker: Some(Worker {
                requests,
                replies,
                watches,
            }),
            shutdown: Arc::new(AtomicBool::new(false)),
            cache: BTreeMap::new(),
            recent: VecDeque::new(),
            pending: VecDeque::new(),
            generation: 0,
            watch_generation: 0,
            watched: BTreeSet::new(),
            show: Show::default(),
            access: Access::default(),
        },
        incoming,
        outgoing,
        watch_updates,
    )
}

fn reply(request: &Request) -> Reply {
    Reply::Listing {
        path: request.path.clone(),
        listing: DirectoryListing {
            entries: Vec::new(),
            truncated: false,
            more: false,
            error: None,
            refused: false,
            generation: request.generation,
        },
    }
}

#[test]
fn reads_only_immediate_entries_and_counts_observed_zip_candidates() {
    let directory = TemporaryDirectory::new();
    fs::create_dir(directory.0.join("folder")).expect("subdirectory");
    fs::create_dir(directory.0.join("directory.zip")).expect("ZIP-named directory");
    fs::write(
        directory.0.join("folder/deep.zip"),
        b"not scanned recursively",
    )
    .expect("nested fixture");
    for name in ["one.zip", "Привет 𐐷.ZIP", "notes.txt"] {
        fs::write(
            directory.0.join(name),
            b"extension candidate; contents not inspected",
        )
        .expect("fixture");
    }
    let listing = scan(&directory.0, ScanLimits::default());
    assert!(!listing.truncated);
    assert!(listing.error.is_none());
    assert_eq!(listing.generation, 7);
    assert_eq!(listing.entries.len(), 4);
    assert_eq!(listing.supported_archive_count(), Some(2));
    assert!(listing.entries[..2].iter().all(|entry| entry.is_directory));
    assert!(
        !listing
            .entries
            .iter()
            .any(|entry| entry.label == "deep.zip")
    );
    let zip_directory = listing
        .entries
        .iter()
        .find(|entry| entry.label == "directory.zip")
        .expect("directory");
    assert!(!zip_directory.is_supported_archive);
    assert_eq!(
        fs::read(directory.0.join("one.zip")).expect("source remains"),
        b"extension candidate; contents not inspected"
    );
}

#[test]
fn lists_supported_archives_and_compressed_streams() {
    let directory = TemporaryDirectory::new();
    for name in [
        "Field Notes.rar",
        "Backup.RAR",
        "Agenda.txt.xz",
        "logs.tar.gz",
        "old.7z",
        "report.docx",
        "notes.txt",
        "one.zip",
    ] {
        fs::write(directory.0.join(name), b"extension candidate").expect("fixture");
    }
    let listing = scan(&directory.0, ScanLimits::default());
    assert!(listing.error.is_none());
    // The DOCX candidate is a document and stays out of the archive list.
    assert_eq!(
        labels(&listing),
        [
            "Agenda.txt.xz",
            "Backup.RAR",
            "Field Notes.rar",
            "logs.tar.gz",
            "old.7z",
            "one.zip"
        ]
    );
    assert_eq!(listing.supported_archive_count(), Some(6));
}

/// Packages and comics are archives under names of their own (#1053).
#[test]
fn lists_packages_and_comics_and_no_documents() {
    let directory = TemporaryDirectory::new();
    let packages = [
        "app.apk", "app.apkm", "app.apks", "app.ipa", "app.xapk", "book.cbz", "lib.aar", "tool.JAR",
    ];
    let others = ["book.epub", "main.obb", "report.docx", "sheet.xlsx"];
    for name in packages.iter().chain(&others) {
        fs::write(directory.0.join(name), b"extension candidate").unwrap();
    }
    let show = Show {
        not_archives: Arc::new(arcforge_core::settings::Settings::default().not_archives()),
        ..Show::default()
    };
    let listing = scan_directory(
        &directory.0,
        7,
        ScanLimits::default(),
        show,
        &AtomicBool::new(false),
        &AtomicBool::new(false),
        || fs::read_dir(&directory.0),
    );
    assert_eq!(labels(&listing), packages);
}

#[test]
fn ordinary_files_do_not_use_the_files_sidebar_budget() {
    let directory = TemporaryDirectory::new();
    for index in 0..16 {
        fs::write(directory.0.join(format!("document-{index}.txt")), b"").unwrap();
    }
    for name in ["one.zip", "two.zip"] {
        fs::write(directory.0.join(name), b"").unwrap();
    }
    let listing = scan(
        &directory.0,
        ScanLimits {
            entries: 2,
            ..ScanLimits::default()
        },
    );
    assert_eq!(labels(&listing), ["one.zip", "two.zip"]);
    assert!(!listing.truncated);
    assert_eq!(listing.supported_archive_count(), Some(2));
}

#[test]
fn requesting_another_page_keeps_rows_visible_and_increases_the_bound() {
    let (mut browser, incoming, outgoing, _) = browser_channels();
    let path = PathBuf::from("fixture");
    browser.request(path.clone()).unwrap();
    let first = incoming.try_recv().unwrap();
    outgoing
        .send(Reply::Listing {
            path: path.clone(),
            listing: DirectoryListing {
                entries: Vec::new(),
                truncated: true,
                more: true,
                error: None,
                refused: false,
                generation: first.generation,
            },
        })
        .unwrap();
    assert!(browser.poll());
    assert!(browser.can_load_more(&path));
    assert!(browser.load_more(path.clone()));
    assert!(browser.listing(&path).is_some());
    assert!(!browser.load_more(path.clone()));
    let second = incoming.try_recv().unwrap();
    assert_eq!(second.entry_limit, first.entry_limit * 2);
    assert!(second.generation > first.generation);
    outgoing.send(reply(&second)).unwrap();
    assert!(browser.poll());
    assert!(!browser.can_load_more(&path));
}

#[test]
fn files_warns_about_a_truncated_scan_and_retries_when_clicked() {
    use crate::tests::painted_text_rect;

    let directory = TemporaryDirectory::new();
    let path = &directory.0;
    fs::write(path.join("notes.zip"), b"").unwrap();
    let (mut browser, requests, replies, _watches) = browser_channels();
    replies
        .send(Reply::Roots(Roots {
            places: vec![Place {
                path: path.clone(),
                label: "Test archives".into(),
                custom: false,
                status: PlaceStatus::Available,
            }],
            error: None,
        }))
        .unwrap();
    assert!(browser.poll());
    browser.request(path.clone()).unwrap();
    let initial = requests.try_recv().unwrap();
    let mut listing = scan(
        path,
        ScanLimits {
            metadata_bytes: 0,
            ..ScanLimits::default()
        },
    );
    assert!(listing.truncated && !listing.more && listing.entries.is_empty());
    listing.generation = initial.generation;
    replies
        .send(Reply::Listing {
            path: path.clone(),
            listing,
        })
        .unwrap();
    let mut workspace = crate::ArchiveWorkspace {
        filesystem: Some(browser),
        filesystem_startup_expanded: true,
        expanded_places: BTreeSet::from([path.clone()]),
        show_sidebar: true,
        ..Default::default()
    };
    workspace.poll_filesystem_favorites();

    let context = egui::Context::default();
    crate::configure_style(&context);
    context.all_styles_mut(|style| {
        style.interaction.tooltip_delay = 0.0;
        style.interaction.show_tooltips_only_when_still = false;
    });
    let mut time = 0.0;
    let mut render = |workspace: &mut crate::ArchiveWorkspace, events| {
        time += 0.1;
        let mut frame = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1100.0, 680.0),
                )),
                time: Some(time),
                events,
                ..Default::default()
            },
            |ui| workspace.show(ui),
        );
        frame.textures_delta.clear();
        frame
    };
    let mut frame = render(&mut workspace, vec![]);
    for _ in 0..3 {
        frame = render(&mut workspace, vec![]);
    }
    let label = "Could not finish scanning. Click to retry.";
    let position = |frame, text| {
        let (rect, clip) = painted_text_rect(frame, text).expect(text);
        assert!(rect.intersects(clip), "Files must paint {text}");
        rect.intersect(clip).center()
    };
    let notice = position(&frame, label);
    let root = position(&frame, "Test archives");
    render(&mut workspace, vec![egui::Event::PointerMoved(root)]);
    let tooltip = format!(
        "{}\nFolder listing is incomplete.",
        crate::native_path::display(path)
    );
    let mut hover = render(&mut workspace, vec![]);
    for _ in 0..3 {
        hover = render(&mut workspace, vec![]);
    }
    position(&hover, &tooltip);

    for pressed in [true, false] {
        render(
            &mut workspace,
            vec![
                egui::Event::PointerMoved(notice),
                egui::Event::PointerButton {
                    pos: notice,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
    let retry = requests
        .try_recv()
        .expect("the retry notice started a scan");
    assert_eq!(retry.path, *path);
    assert!(retry.generation > initial.generation);
    let mut listing = scan(path, ScanLimits::default());
    assert!(!listing.truncated);
    listing.generation = retry.generation;
    replies
        .send(Reply::Listing {
            path: path.clone(),
            listing,
        })
        .unwrap();
    workspace.poll_filesystem_favorites();
    let frame = render(&mut workspace, vec![]);
    assert!(painted_text_rect(&frame, "notes.zip").is_some());
    assert!(painted_text_rect(&frame, label).is_none());
}

#[test]
fn files_lists_one_row_for_a_volume_set_unless_every_volume_is_asked_for() {
    let directory = TemporaryDirectory::new();
    for name in [
        "set.part1.rar",
        "set.part2.rar",
        "set.part3.rar",
        "wide.part01.RAR",
        "wide.part02.rar",
        "lost.part2.rar",
        "part2.zip",
        "plain.rar",
    ] {
        fs::write(directory.0.join(name), b"fixture").unwrap();
    }
    let listed = |show| {
        let listing = scan_directory(
            &directory.0,
            7,
            ScanLimits::default(),
            show,
            &AtomicBool::new(false),
            &AtomicBool::new(false),
            || fs::read_dir(&directory.0),
        );
        labels(&listing)
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        listed(Show::default()),
        [
            "lost.part2.rar",
            "part2.zip",
            "plain.rar",
            "set.part1.rar",
            "wide.part01.RAR"
        ],
        "a later volume without its first one stays"
    );
    let every = listed(Show {
        every_volume: true,
        ..Show::default()
    });
    assert_eq!(every.len(), 8);
}

#[test]
fn files_that_settings_lists_as_documents_are_left_out() {
    let directory = TemporaryDirectory::new();
    for name in ["notes.zip", "comic.CBZ", "backup.7z"] {
        fs::write(directory.0.join(name), b"fixture").unwrap();
    }
    let listed = |extensions: &[&str]| {
        let listing = scan_directory(
            &directory.0,
            7,
            ScanLimits::default(),
            Show {
                not_archives: Arc::new(extensions.iter().map(|&name| name.to_owned()).collect()),
                ..Show::default()
            },
            &AtomicBool::new(false),
            &AtomicBool::new(false),
            || fs::read_dir(&directory.0),
        );
        labels(&listing)
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let every = listed(&[]);
    assert!(every.iter().any(|name| name == "backup.7z"), "{every:?}");
    let fewer = listed(&["7z"]);
    assert_eq!(fewer.len(), every.len() - 1);
    assert!(!fewer.iter().any(|name| name == "backup.7z"), "{fewer:?}");
}

#[test]
fn waiting_for_folder_access_does_not_spend_the_listing_budget() {
    let directory = TemporaryDirectory::new();
    for name in ["one.zip", "two.zip"] {
        fs::write(directory.0.join(name), b"fixture").unwrap();
    }
    let limits = ScanLimits::default();
    let access_wait = limits.elapsed + Duration::from_millis(50);
    let listing = scan_directory(
        &directory.0,
        7,
        limits,
        Show::default(),
        &AtomicBool::new(false),
        &AtomicBool::new(false),
        || {
            // A protected directory may block in open or on the first read.
            std::thread::sleep(access_wait);
            Ok(fs::read_dir(&directory.0)?
                .enumerate()
                .map(|(index, entry)| {
                    if index == 0 {
                        std::thread::sleep(access_wait);
                    }
                    entry
                }))
        },
    );
    assert_eq!(labels(&listing), ["one.zip", "two.zip"]);
    assert_eq!(listing.supported_archive_count(), Some(2));
}

#[test]
fn count_is_unavailable_for_truncated_timed_out_or_failed_observations() {
    let directory = TemporaryDirectory::new();
    fs::write(directory.0.join("one.zip"), b"one").expect("fixture");
    fs::write(directory.0.join("two.zip"), b"two").expect("fixture");
    let exact = scan(
        &directory.0,
        ScanLimits {
            entries: 2,
            ..ScanLimits::default()
        },
    );
    assert_eq!(exact.supported_archive_count(), Some(2));
    for limits in [
        ScanLimits {
            entries: 1,
            ..ScanLimits::default()
        },
        ScanLimits {
            metadata_bytes: 1,
            ..ScanLimits::default()
        },
        ScanLimits {
            elapsed: Duration::ZERO,
            ..ScanLimits::default()
        },
    ] {
        let partial = scan(&directory.0, limits);
        assert!(partial.truncated);
        assert_eq!(partial.supported_archive_count(), None);
    }
    let failed = scan(&directory.0.join("absent"), ScanLimits::default());
    assert!(failed.error.is_some());
    assert_eq!(failed.supported_archive_count(), None);
    let cancelled_path = directory.0.join("also-absent");
    let cancelled = scan_directory(
        &cancelled_path,
        1,
        ScanLimits::default(),
        Show::default(),
        &AtomicBool::new(true),
        &AtomicBool::new(false),
        || fs::read_dir(&cancelled_path),
    );
    assert!(cancelled.truncated);
    assert!(
        cancelled.error.is_none(),
        "cancellation was checked before read_dir"
    );
    assert!(cancelled.entries.is_empty());
}

#[test]
fn roots_are_actual_existing_directories_without_creating_missing_places() {
    let directory = TemporaryDirectory::new();
    let desktop = directory.0.join("Actual Desktop");
    fs::create_dir(&desktop).expect("existing configured directory");
    let missing = directory.0.join("Missing Documents");
    let regular = directory.0.join("Downloads-file");
    fs::write(&regular, b"not a directory").expect("regular fixture");
    let roots = existing_roots(
        [
            ("Desktop", Some(desktop.clone())),
            ("Documents", Some(missing.clone())),
            ("Downloads", Some(regular)),
        ],
        &AtomicBool::new(false),
    );
    assert_eq!(
        roots.places,
        vec![Place {
            path: desktop,
            label: "Desktop".into(),
            custom: false,
            status: PlaceStatus::Available,
        }]
    );
    assert!(
        roots
            .error
            .as_deref()
            .expect("invalid configured root")
            .contains("Downloads")
    );
    assert!(!missing.exists());
}

fn place(path: &str, label: &str) -> Place {
    Place {
        path: path.into(),
        label: label.into(),
        custom: false,
        status: PlaceStatus::Available,
    }
}

#[test]
fn files_does_not_list_a_protected_downloads_folder_at_start_on_macos() {
    let home = Path::new("/Users/fixture");
    let places = [
        place("/Users/fixture/Desktop", "Desktop"),
        place("/Users/fixture/Documents", "Documents"),
        place("/Users/fixture/Downloads", "Downloads"),
    ];
    let expected = |list| {
        Some(StartupPlace {
            path: "/Users/fixture/Downloads".into(),
            list,
        })
    };
    assert_eq!(
        startup_place_for(&places, Some(home), true),
        expected(false)
    );
    // Windows and Linux ask no privacy question, so Files still opens it.
    assert_eq!(
        startup_place_for(&places, Some(home), false),
        expected(true)
    );
    assert_eq!(startup_place_for(&[], Some(home), true), None);
}

#[test]
fn files_lists_an_unprotected_first_place_at_start_on_macos() {
    let home = Path::new("/Users/fixture");
    let listed = startup_place_for(&[place("/Users/fixture", "Home")], Some(home), true);
    assert_eq!(
        listed,
        Some(StartupPlace {
            path: "/Users/fixture".into(),
            list: true,
        })
    );
    let first = startup_place_for(
        &[
            place("/Volumes/Backup", "Backup"),
            place("/Users/fixture/Archives", "Archives"),
        ],
        Some(home),
        true,
    );
    assert_eq!(first.map(|place| place.list), Some(false));
}

#[test]
fn privacy_protected_folders_follow_macos_tcc() {
    let home = Some(Path::new("/Users/fixture"));
    for protected in [
        "/Users/fixture/Desktop",
        "/Users/fixture/Documents/Projects",
        "/Users/fixture/Downloads",
        "/Users/fixture/Library/Mobile Documents/com~apple~CloudDocs",
        "/Users/fixture/Library/CloudStorage/Provider-Account",
        "/Volumes/USB Stick",
        "/Volumes/share",
    ] {
        assert!(privacy_protected(Path::new(protected), home), "{protected}");
    }
    for open in [
        "/Users/fixture",
        "/Users/fixture/Archives",
        "/Users/fixture/DownloadsArchive",
        "/Users/fixture/Library/Caches",
        "/private/tmp/archives",
        "/Users/Shared",
    ] {
        assert!(!privacy_protected(Path::new(open), home), "{open}");
    }
    assert!(!privacy_protected(
        Path::new("/Users/fixture/Downloads"),
        None
    ));
}

#[test]
fn retries_reject_stale_generations_without_cancelling_another_folder() {
    let (mut browser, incoming, _outgoing, _watch_updates) = browser_channels();
    browser.request("first".into()).expect("first request");
    let first = incoming.try_recv().expect("first queued");
    browser
        .request("second".into())
        .expect("independent request");
    let second = incoming.try_recv().expect("second queued");
    browser.refresh("first".into()).expect("retry first");
    let replacement = incoming.try_recv().expect("replacement queued");
    assert!(first.cancelled.load(Ordering::Relaxed));
    assert!(!second.cancelled.load(Ordering::Relaxed));
    assert!(
        !browser.apply(reply(&first)),
        "superseded reply must not become visible"
    );
    assert!(browser.pending(Path::new("first")));
    assert!(browser.listing(Path::new("first")).is_none());
    assert!(browser.apply(reply(&second)));
    assert!(browser.apply(reply(&replacement)));
    assert_eq!(
        browser
            .listing(Path::new("first"))
            .expect("latest listing")
            .generation,
        replacement.generation
    );
    assert!(!browser.pending(Path::new("first")));
}

#[test]
fn a_folder_scanned_again_keeps_its_listing_until_the_new_one_arrives() {
    let (mut browser, incoming, _outgoing, _watch_updates) = browser_channels();
    browser.request("folder".into()).expect("first request");
    let first = incoming.try_recv().expect("first queued");
    assert!(browser.apply(reply(&first)));
    let shown = browser
        .listing(Path::new("folder"))
        .expect("first listing")
        .generation;
    browser.refresh("folder".into()).expect("scan again");
    let second = incoming.try_recv().expect("second queued");
    assert!(browser.pending(Path::new("folder")));
    assert_eq!(
        browser
            .listing(Path::new("folder"))
            .expect("the last listing stays")
            .generation,
        shown
    );
    assert!(browser.apply(reply(&second)));
    assert_eq!(
        browser
            .listing(Path::new("folder"))
            .expect("new listing")
            .generation,
        second.generation
    );
    assert!(!browser.pending(Path::new("folder")));
}

#[test]
fn cancelled_queue_item_wakes_its_pending_replacement_without_user_input() {
    let directory = TemporaryDirectory::new();
    fs::write(directory.0.join("observed.zip"), b"extension candidate").expect("fixture");
    let (mut browser, incoming, outgoing, watch_updates) = browser_channels();
    browser
        .request(directory.0.clone())
        .expect("initial request");
    let superseded = incoming.try_recv().expect("first request consumed");
    browser
        .refresh(directory.0.clone())
        .expect("queued replacement");
    browser
        .refresh(directory.0.clone())
        .expect("replacement waits for channel capacity");
    assert!(superseded.cancelled.load(Ordering::Relaxed));
    assert_eq!(browser.pending.len(), 1);
    let generation = browser.generation;

    // Exercise the production worker loop with a deterministic event-loop wake
    // boundary. The cancelled queued item performs no filesystem I/O; only its
    // latest replacement scans the isolated fixture after the UI is notified.
    let (wake_sender, wake_receiver) = mpsc::channel();
    let shutdown = browser.shutdown.clone();
    let worker = std::thread::spawn(move || {
        run_requests(incoming, watch_updates, outgoing, &shutdown, || {
            let _ = wake_sender.send(());
        });
    });
    let woke_after_discard = wake_receiver.recv_timeout(Duration::from_secs(2)).is_ok();
    let completed = if woke_after_discard {
        // Only the actual worker wake drives this poll; no unrelated UI event
        // or periodic spinner is allowed to rescue the replacement request.
        browser.poll();
        let completion_wake = wake_receiver.recv_timeout(Duration::from_secs(2)).is_ok();
        if completion_wake {
            browser.poll();
        }
        completion_wake
            && browser.listing(&directory.0).is_some_and(|listing| {
                listing.generation == generation
                    && listing.supported_archive_count() == Some(1)
                    && !browser.pending(&directory.0)
            })
    } else {
        false
    };
    // Close channels before asserting so the broken baseline also terminates
    // its worker instead of leaving a waiting test thread behind.
    drop(browser);
    worker.join().expect("filesystem worker stopped");
    assert!(
        woke_after_discard,
        "discarding cancelled work must wake the pending UI queue"
    );
    assert!(
        completed,
        "the newest scan must complete without unrelated user input"
    );
}

#[test]
fn queue_is_bounded_and_cached_requests_do_not_rescan() {
    let (mut browser, incoming, _outgoing, _watch_updates) = browser_channels();
    browser.request("cached".into()).expect("initial scan");
    let initial = incoming.try_recv().expect("request");
    assert!(browser.apply(reply(&initial)));
    browser.request("cached".into()).expect("cached access");
    assert!(incoming.try_recv().is_err());
    assert_eq!(browser.generation, initial.generation);
    for index in 0..=MAX_PENDING {
        browser
            .request(format!("folder-{index}").into())
            .expect("bounded backlog");
    }
    assert_eq!(browser.pending.len(), MAX_PENDING);
    assert!(browser.request("beyond-queue-limit".into()).is_err());
    assert!(!browser.cache.contains_key(Path::new("beyond-queue-limit")));
    browser
        .refresh("folder-1".into())
        .expect("replace queued request without growing queue");
    assert_eq!(browser.pending.len(), MAX_PENDING);
}

#[test]
fn cache_evicts_completed_observations_and_disconnection_clears_pending() {
    let (mut browser, incoming, outgoing, _watch_updates) = browser_channels();
    for index in 0..=MAX_CACHE {
        browser
            .request(format!("folder-{index}").into())
            .expect("request");
        let request = incoming.try_recv().expect("queued request");
        assert!(browser.apply(reply(&request)));
    }
    assert_eq!(browser.cache.len(), MAX_CACHE);
    assert!(browser.listing(Path::new("folder-0")).is_none());
    browser.request("pending".into()).expect("last request");
    drop(outgoing);
    assert!(browser.poll());
    assert!(!browser.pending(Path::new("pending")));
    assert!(
        browser
            .listing(Path::new("pending"))
            .expect("failed pending observation")
            .error
            .is_some()
    );
    assert!(browser.roots_error().is_some());
    assert!(
        !browser.poll(),
        "unchanged state does not rebuild the UI cache"
    );

    let (mut browser, incoming, _outgoing, _watch_updates) = browser_channels();
    drop(incoming);
    assert!(browser.request("disconnected-submit".into()).is_err());
    assert!(!browser.pending(Path::new("disconnected-submit")));
    assert!(
        browser
            .listing(Path::new("disconnected-submit"))
            .expect("failed submission")
            .error
            .is_some()
    );
}

#[test]
fn poll_reports_only_visible_changes() {
    let (mut browser, _incoming, outgoing, _watch_updates) = browser_channels();
    outgoing
        .send(Reply::Roots(Roots::default()))
        .expect("discovery result");
    assert!(browser.poll());
    assert!(!browser.roots_pending());
    assert!(browser.roots().is_empty());
    assert!(!browser.poll());
    outgoing
        .send(Reply::Listing {
            path: "not-requested".into(),
            listing: DirectoryListing {
                entries: Vec::new(),
                truncated: false,
                more: false,
                error: None,
                refused: false,
                generation: 9,
            },
        })
        .expect("stale reply");
    assert!(!browser.poll());
}

#[test]
fn custom_places_keep_order_and_late_work_cannot_reintroduce_a_removed_place() {
    let directory = TemporaryDirectory::new();
    let first = FavoritePlace {
        path: directory.0.join("First"),
        label: "Work".into(),
    };
    let second = FavoritePlace {
        path: directory.0.join("Second"),
        label: "Backups".into(),
    };
    fs::create_dir(&first.path).unwrap();
    fs::create_dir(&second.path).unwrap();
    let (mut browser, incoming, _outgoing, watch_updates) = browser_channels();
    browser
        .set_custom_places(&[first.clone(), second.clone()])
        .unwrap();
    let watch = watch_updates.try_recv().expect("custom roots watched");
    assert_eq!(watch.paths, [first.path.clone(), second.path.clone()]);
    assert_eq!(
        browser
            .roots()
            .iter()
            .map(|place| (&place.path, place.label.as_str(), &place.status))
            .collect::<Vec<_>>(),
        [
            (&first.path, "Work", &PlaceStatus::Checking),
            (&second.path, "Backups", &PlaceStatus::Checking),
        ]
    );

    browser.request(first.path.clone()).unwrap();
    let stale_scan = incoming.try_recv().unwrap();
    browser
        .set_custom_places(std::slice::from_ref(&second))
        .unwrap();
    assert!(!browser.apply(reply(&stale_scan)));
    assert!(browser.roots().iter().all(|place| place.path != first.path));
    assert!(!browser.cache.contains_key(&first.path));
}

#[test]
fn watched_status_and_changes_use_current_generations_and_refresh_only_the_right_cache() {
    let directory = TemporaryDirectory::new();
    let path = directory.0.join("Place");
    fs::create_dir(&path).unwrap();
    let favorite = FavoritePlace {
        path: path.clone(),
        label: "Place".into(),
    };
    let (mut browser, incoming, _outgoing, watch_updates) = browser_channels();
    browser.set_custom_places(&[favorite]).unwrap();
    let first_watch = watch_updates.try_recv().unwrap();
    assert!(browser.apply(Reply::Watched {
        generation: first_watch.generation,
        observations: vec![(path.clone(), observe_path(&path), false)],
    }));
    assert_eq!(browser.roots()[0].status, PlaceStatus::Available);

    browser.request(path.clone()).unwrap();
    let initial = incoming.try_recv().unwrap();
    assert!(browser.apply(reply(&initial)));
    let initial_generation = initial.generation;
    let expanded = BTreeSet::from([path.clone()]);
    browser.watch(&expanded).unwrap();
    let current_watch = watch_updates.try_recv().unwrap();
    assert!(!browser.apply(Reply::Watched {
        generation: first_watch.generation,
        observations: vec![(path.clone(), PathObservation::Missing, true)],
    }));
    assert!(browser.listing(&path).is_some(), "stale watch was ignored");

    assert!(browser.apply(Reply::Watched {
        generation: current_watch.generation,
        observations: vec![(path.clone(), PathObservation::Missing, true)],
    }));
    let refresh = incoming.try_recv().expect("changed directory rescanned");
    assert_eq!(refresh.path, path);
    assert!(refresh.generation > initial_generation);
    assert_eq!(browser.roots()[0].status, PlaceStatus::Missing);
}

#[test]
fn watcher_reports_disappearance_and_reappearance_without_recursive_indexing() {
    let directory = TemporaryDirectory::new();
    let path = directory.0.join("Removable");
    let mut watcher = Watcher::default();
    let initial = watcher.configure(WatchSet {
        generation: 7,
        paths: vec![path.clone()],
    });
    assert!(matches!(
        initial,
        Reply::Watched {
            generation: 7,
            observations,
        } if observations == vec![(path.clone(), PathObservation::Missing, false)]
    ));

    fs::create_dir(&path).unwrap();
    watcher.checked = Some(Instant::now() - WATCH_INTERVAL);
    assert!(matches!(
        watcher.poll(),
        Some(Reply::Watched { observations, .. })
            if observations.len() == 1
                && observations[0].0 == path
                && matches!(observations[0].1, PathObservation::Available { .. })
                && observations[0].2
    ));
    fs::remove_dir(&path).unwrap();
    watcher.checked = Some(Instant::now() - WATCH_INTERVAL);
    assert!(matches!(
        watcher.poll(),
        Some(Reply::Watched { observations, .. })
            if observations == vec![(path, PathObservation::Missing, true)]
    ));
}

#[cfg(target_os = "linux")]
#[test]
fn native_non_utf8_paths_survive_listing_without_replacement_names() {
    use std::os::unix::ffi::OsStringExt;
    let directory = TemporaryDirectory::new();
    let name = std::ffi::OsString::from_vec(b"native-\xff.ZIP".to_vec());
    let path = directory.0.join(name);
    fs::write(&path, b"native path fixture").expect("Linux native filename");
    let listing = scan(&directory.0, ScanLimits::default());
    assert_eq!(listing.entries.len(), 1);
    assert_eq!(listing.entries[0].path, path);
    assert!(listing.entries[0].is_supported_archive);
    assert!(!listing.entries[0].label.contains('\u{fffd}'));
}

#[cfg(unix)]
#[test]
fn symlink_kinds_are_observed_without_recursive_traversal() {
    use std::os::unix::fs::symlink;
    let directory = TemporaryDirectory::new();
    fs::create_dir(directory.0.join("target-directory")).expect("directory");
    symlink(
        directory.0.join("target-directory"),
        directory.0.join("linked-directory"),
    )
    .expect("symlink");
    symlink(directory.0.join("missing"), directory.0.join("broken.zip")).expect("broken link");
    let listing = scan(&directory.0, ScanLimits::default());
    assert!(
        listing
            .entries
            .iter()
            .find(|entry| entry.label == "linked-directory")
            .expect("link")
            .is_directory
    );
    assert!(
        !listing
            .entries
            .iter()
            .find(|entry| entry.label == "broken.zip")
            .expect("broken link")
            .is_supported_archive
    );
    assert!(listing.error.is_some());
    assert_eq!(listing.supported_archive_count(), None);
}

/// Run a platform tool that marks a fixture hidden, as a user would.
fn mark_hidden(path: &Path) {
    let status = if cfg!(target_os = "macos") {
        std::process::Command::new("chflags")
            .arg("hidden")
            .arg(path)
            .status()
    } else {
        std::process::Command::new("attrib")
            .arg("+h")
            .arg(path)
            .status()
    }
    .expect("the platform's hide tool");
    assert!(status.success());
}

#[test]
fn hidden_entries_are_left_out_until_shown() {
    let directory = TemporaryDirectory::new();
    for folder in [".config", "Projects", "backup~"] {
        fs::create_dir(directory.0.join(folder)).unwrap();
    }
    fs::write(directory.0.join(".secret.zip"), b"").unwrap();
    fs::write(directory.0.join("visible.zip"), b"").unwrap();
    fs::create_dir(directory.0.join("flagged")).unwrap();
    if cfg!(any(target_os = "macos", windows)) {
        mark_hidden(&directory.0.join("flagged"));
    }
    // GNOME Files hides the names a folder lists in its .hidden file.
    fs::write(directory.0.join(".hidden"), b"listed\n\nmissing\n").unwrap();
    fs::create_dir(directory.0.join("listed")).unwrap();

    let default = scan(&directory.0, ScanLimits::default());
    let shown = scan_with_hidden(&directory.0, ScanLimits::default(), true);
    let expected: &[&str] = if cfg!(target_os = "macos") {
        // Dot names and the Finder flag; "~" and .hidden are GNOME rules.
        &["Projects", "backup~", "listed", "visible.zip"]
    } else if cfg!(windows) {
        // Explorer hides by attribute only: dot names stay visible.
        &[
            ".config",
            "Projects",
            "backup~",
            "listed",
            ".secret.zip",
            "visible.zip",
        ]
    } else {
        &["Projects", "flagged", "visible.zip"]
    };
    assert_eq!(labels(&default), expected);
    assert_eq!(
        default.supported_archive_count(),
        Some(
            expected
                .iter()
                .filter(|name| name.ends_with(".zip"))
                .count()
        )
    );
    assert_eq!(shown.entries.len(), 7, "{:?}", labels(&shown));
    assert_eq!(shown.supported_archive_count(), Some(2));
}

#[test]
fn hidden_entries_do_not_use_the_entry_limit() {
    let directory = TemporaryDirectory::new();
    for index in 0..4 {
        fs::create_dir(directory.0.join(format!(".cache{index}"))).unwrap();
    }
    fs::create_dir(directory.0.join("Documents")).unwrap();
    fs::create_dir(directory.0.join("Music")).unwrap();
    if cfg!(windows) {
        for index in 0..4 {
            mark_hidden(&directory.0.join(format!(".cache{index}")));
        }
    }
    let limits = ScanLimits {
        entries: 2,
        ..ScanLimits::default()
    };
    let default = scan(&directory.0, limits);
    assert_eq!(labels(&default), ["Documents", "Music"]);
    assert!(!default.truncated);
    assert!(scan_with_hidden(&directory.0, limits, true).truncated);
}

#[cfg(windows)]
#[test]
fn protected_system_files_stay_hidden_when_hidden_files_are_shown() {
    let directory = TemporaryDirectory::new();
    let protected = directory.0.join("protected");
    fs::create_dir(&protected).unwrap();
    let status = std::process::Command::new("attrib")
        .args(["+h", "+s"])
        .arg(&protected)
        .status()
        .unwrap();
    assert!(status.success());
    let shown = scan_with_hidden(&directory.0, ScanLimits::default(), true);
    assert!(shown.entries.is_empty(), "{:?}", labels(&shown));
}

#[test]
fn showing_hidden_files_scans_cached_folders_again() {
    let (mut browser, incoming, outgoing, _watch_updates) = browser_channels();
    let path = PathBuf::from("/fixture");
    browser.request(path.clone()).unwrap();
    let first = incoming.try_recv().unwrap();
    assert!(!first.show.hidden);
    outgoing.send(reply(&first)).unwrap();
    assert!(browser.poll());
    assert!(browser.listing(&path).is_some());

    browser.set_show_hidden(true);
    assert!(browser.pending(&path), "the cached folder is scanned again");
    let again = incoming.try_recv().unwrap();
    assert!(again.show.hidden);
    assert!(again.generation > first.generation);
    // Choosing the same again does not scan.
    outgoing.send(reply(&again)).unwrap();
    assert!(browser.poll());
    browser.set_show_hidden(true);
    assert!(!browser.pending(&path));
}
