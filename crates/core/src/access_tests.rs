//! The balance of starts and stops, and what a bookmark that no longer
//! works does, with a sandbox that counts.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

/// A sandbox whose bookmarks are the text of a path. It allows the folders
/// that a bookmark has started, and those in `chosen`, which stand for the
/// ones the user named since the application started.
#[derive(Clone, Default)]
struct Counting(Arc<Counts>);

#[derive(Default)]
struct Counts {
    starts: AtomicUsize,
    stops: AtomicUsize,
    bookmarks: AtomicUsize,
    writable_bookmarks: AtomicUsize,
    running: Mutex<BTreeMap<PathBuf, usize>>,
    chosen: Mutex<Vec<PathBuf>>,
    /// Where a bookmarked folder is now, when it is not where it was.
    moved: Mutex<BTreeMap<PathBuf, PathBuf>>,
    revoked: Mutex<Vec<PathBuf>>,
    stale: Mutex<Vec<PathBuf>>,
}

impl Counting {
    fn choose(&self, path: &str) {
        self.0.chosen.lock().unwrap().push(path.into());
    }

    fn balance(&self) -> (usize, usize) {
        (
            self.0.starts.load(Ordering::SeqCst),
            self.0.stops.load(Ordering::SeqCst),
        )
    }
}

impl Sandbox for Counting {
    fn refuses(&self, path: &Path, _: Use) -> bool {
        let running = self.0.running.lock().unwrap();
        let chosen = self.0.chosen.lock().unwrap();
        !running
            .keys()
            .chain(chosen.iter())
            .any(|folder| path.starts_with(folder))
    }

    fn bookmark(&self, path: &Path, access: BookmarkAccess) -> io::Result<Vec<u8>> {
        let need = match access {
            BookmarkAccess::ReadOnly => Use::Read,
            BookmarkAccess::ReadWrite => Use::Change,
        };
        if self.refuses(path, need) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        self.0.bookmarks.fetch_add(1, Ordering::SeqCst);
        if access == BookmarkAccess::ReadWrite {
            self.0.writable_bookmarks.fetch_add(1, Ordering::SeqCst);
        }
        self.0.stale.lock().unwrap().retain(|stale| stale != path);
        Ok(path.to_str().unwrap().as_bytes().to_vec())
    }

    fn start(&self, bookmark: &[u8]) -> io::Result<Started> {
        let path = PathBuf::from(std::str::from_utf8(bookmark).unwrap());
        if self.0.revoked.lock().unwrap().contains(&path) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        let stale = self.0.stale.lock().unwrap().contains(&path);
        let path = self
            .0
            .moved
            .lock()
            .unwrap()
            .get(&path)
            .cloned()
            .unwrap_or(path);
        self.0.starts.fetch_add(1, Ordering::SeqCst);
        *self
            .0
            .running
            .lock()
            .unwrap()
            .entry(path.clone())
            .or_default() += 1;
        let (counts, started) = (Arc::clone(&self.0), path.clone());
        Ok(Started {
            path,
            stale,
            stop: Box::new(move || {
                counts.stops.fetch_add(1, Ordering::SeqCst);
                let mut running = counts.running.lock().unwrap();
                let count = running.get_mut(&started).unwrap();
                *count -= 1;
                if *count == 0 {
                    running.remove(&started);
                }
            }),
        })
    }
}

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "arcforge-access-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn file(&self) -> Option<PathBuf> {
        Some(self.0.join("settings").join(ACCESS_FILE))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn hold(access: &Access, path: &str) -> Vec<Grant> {
    access.hold([Path::new(path)])
}

#[test]
fn the_other_editions_have_every_folder_and_hold_nothing() {
    let access = Access::default();
    assert!(!access.is_sandboxed());
    assert!(access.allows(Path::new("/nowhere"), Use::Change));
    access.keep(Path::new("/nowhere")).unwrap();
    access.forget(Path::new("/nowhere")).unwrap();
    assert!(hold(&access, "/nowhere/report.zip").is_empty());
}

#[test]
fn access_starts_once_and_stops_with_the_last_holder() {
    let sandbox = Counting::default();
    let access = Access::sandboxed(sandbox.clone(), None);
    sandbox.choose("/work");
    access.keep(Path::new("/work")).unwrap();
    assert_eq!(sandbox.balance(), (0, 0));

    let job = access.hold(["/work/a.zip", "/work/out", "/elsewhere/b"].map(Path::new));
    assert_eq!(job.len(), 1);
    assert_eq!(job[0].path(), Path::new("/work"));
    let document = hold(&access, "/work/a.zip");
    let copied = document.clone();
    assert_eq!(sandbox.balance(), (1, 0));
    drop(job);
    drop(document);
    assert_eq!(sandbox.balance(), (1, 0), "a holder is left");
    drop(copied);
    assert_eq!(sandbox.balance(), (1, 1));

    // The next job starts it again, on another thread as well.
    let job = hold(&access, "/work/inner/c.zip");
    assert_eq!(sandbox.balance(), (2, 1));
    std::thread::spawn(move || drop(job)).join().unwrap();
    assert_eq!(sandbox.balance(), (2, 2));
}

#[test]
fn a_folder_is_allowed_while_it_is_held_and_not_after() {
    let sandbox = Counting::default();
    sandbox.choose("/work");
    let folder = Folder::new();
    Access::sandboxed(sandbox, folder.file())
        .keep(Path::new("/work"))
        .unwrap();

    // The next run has the bookmark and not what the user named in this one.
    let sandbox = Counting::default();
    let access = Access::sandboxed(sandbox.clone(), folder.file());
    let work = Path::new("/work");
    assert!(!access.allows(work, Use::Change));
    let held = access.hold([work]);
    assert!(access.allows(work, Use::Change));
    assert!(!access.allows(Path::new("/"), Use::Change));
    assert!(!access.allows(Path::new("/workshop"), Use::Change));
    drop(held);
    assert!(!access.allows(work, Use::Change));
    assert_eq!(sandbox.balance(), (1, 1));
}

#[test]
fn a_recent_archive_restores_only_that_file_and_releases_it_with_its_last_holder() {
    use crate::settings::{RecentArchiveChange, Settings};

    let folder = Folder::new();
    let root = folder.0.canonicalize().unwrap();
    let archive = root.join("recent.zip");
    let sibling = root.join("other.zip");
    fs::write(&archive, b"recent").unwrap();
    fs::write(&sibling, b"other").unwrap();
    let preferences = root.join("settings.json");
    let sandbox = Counting::default();
    sandbox.choose(archive.to_str().unwrap());
    let opened = Access::sandboxed_for_settings(sandbox.clone(), Some(&preferences));
    let source = HostFile::open_selected(&archive).unwrap();
    let bookmark = opened.make_recent_archive_bookmark(&source).unwrap();
    assert_eq!(
        sandbox.0.writable_bookmarks.load(Ordering::SeqCst),
        0,
        "remembering a recent archive must not create a writable bookmark"
    );
    let mut settings = Settings::default();
    settings.update_recent_archives(&RecentArchiveChange::Opened(archive.clone()));
    settings.remember_recent_archive_bookmark(&archive, &bookmark);
    settings.save(&preferences).unwrap();

    let sandbox = Counting::default();
    let restarted = Access::sandboxed_for_settings(sandbox.clone(), Some(&preferences));
    assert!(!restarted.allows(&archive, Use::Read));
    let open = restarted.hold_recent_archive(&archive).unwrap();
    let doc = restarted.hold([archive.as_path()]);
    assert_eq!(doc.len(), 1);
    assert!(restarted.allows(&archive, Use::Read));
    assert!(!restarted.allows(&sibling, Use::Read));
    assert!(
        restarted
            .hold([sibling.as_path(), root.as_path()])
            .is_empty()
    );
    assert!(restarted.hold([archive.join("child").as_path()]).is_empty());
    assert_eq!(sandbox.balance(), (1, 0));
    settings.remember_recent_archive_bookmark(
        &archive,
        &RecentArchiveBookmark {
            data: sibling.to_str().unwrap().as_bytes().to_vec(),
            ..bookmark
        },
    );
    settings.save(&preferences).unwrap();
    assert!(restarted.hold_recent_archive(&archive).is_none());
    assert_eq!(
        sandbox.balance(),
        (2, 1),
        "the different bookmark was checked and stopped"
    );
    drop(open);
    assert!(restarted.allows(&archive, Use::Read));
    settings.update_recent_archives(&RecentArchiveChange::Cleared);
    settings.save(&preferences).unwrap();
    assert!(restarted.hold_recent_archive(&archive).is_none());
    drop(doc);
    assert!(!restarted.allows(&archive, Use::Read));
    assert!(restarted.hold([archive.as_path()]).is_empty());
    assert_eq!(sandbox.balance(), (2, 2));
}

#[test]
fn a_replaced_archive_cannot_get_the_opened_files_recent_bookmark() {
    let directory = Folder::new();
    let file = directory.0.join("original.zip");
    fs::write(&file, b"opened").unwrap();
    let file = file.canonicalize().unwrap();
    let source = HostFile::open_selected(&file).unwrap();
    fs::rename(&file, file.with_extension("old")).unwrap();
    fs::write(&file, b"replacement").unwrap();

    let sandbox = Counting::default();
    // Permission to the surrounding folder would let the app create a
    // bookmark for the replacement if it checked only the selected path.
    sandbox.choose(file.parent().unwrap().to_str().unwrap());
    let access = Access::sandboxed_for_settings(sandbox.clone(), None);
    assert!(access.make_recent_archive_bookmark(&source).is_none());
    assert_eq!(sandbox.0.bookmarks.load(Ordering::SeqCst), 0);
}

#[test]
fn a_recent_bookmark_does_not_authorize_an_archive_at_the_old_path_of_a_moved_one() {
    use crate::settings::{RecentArchiveChange, Settings};

    let folder = Folder::new();
    let root = folder.0.canonicalize().unwrap();
    let original = root.join("original.zip");
    let moved = root.join("moved.zip");
    fs::write(&original, b"original").unwrap();
    let preferences = root.join("settings.json");
    let sandbox = Counting::default();
    sandbox.choose(original.to_str().unwrap());
    let opened = Access::sandboxed_for_settings(sandbox, Some(&preferences));
    let bookmark = opened
        .make_recent_archive_bookmark(&HostFile::open_selected(&original).unwrap())
        .unwrap();
    let mut settings = Settings::default();
    settings.update_recent_archives(&RecentArchiveChange::Opened(original.clone()));
    settings.remember_recent_archive_bookmark(&original, &bookmark);
    settings.save(&preferences).unwrap();
    fs::rename(&original, &moved).unwrap();
    fs::write(&original, b"original").unwrap();
    // macOS may resolve the bookmark to a byte-identical replacement at the
    // old path rather than to the moved file.
    let sandbox = Counting::default();
    let access = Access::sandboxed_for_settings(sandbox.clone(), Some(&preferences));
    assert!(access.hold_recent_archive(&original).is_none());
    assert!(!access.allows(&original, Use::Read));
    assert_eq!(sandbox.balance(), (1, 1));
    sandbox
        .0
        .moved
        .lock()
        .unwrap()
        .insert(original.clone(), moved);
    assert!(access.hold_recent_archive(&original).is_none());
    assert_eq!(sandbox.balance(), (2, 2));
}

#[test]
fn a_folder_that_was_moved_gives_no_access_to_its_old_path() {
    let sandbox = Counting::default();
    let access = Access::sandboxed(sandbox.clone(), None);
    sandbox.choose("/work");
    access.keep(Path::new("/work")).unwrap();
    sandbox
        .0
        .moved
        .lock()
        .unwrap()
        .insert("/work".into(), "/archive/work".into());
    assert!(hold(&access, "/work/a.zip").is_empty());
    assert_eq!(sandbox.balance(), (1, 1), "what started was stopped");
    // It is used again once it is back.
    sandbox.0.moved.lock().unwrap().clear();
    assert_eq!(hold(&access, "/work/a.zip").len(), 1);
    assert_eq!(sandbox.balance(), (2, 2));
}

#[test]
fn a_revoked_bookmark_gives_no_access_and_starts_nothing() {
    let sandbox = Counting::default();
    let access = Access::sandboxed(sandbox.clone(), None);
    for path in ["/work", "/work/inner"] {
        sandbox.choose(path);
        access.keep(Path::new(path)).unwrap();
    }
    sandbox.0.revoked.lock().unwrap().push("/work/inner".into());
    // The folder around it still holds the file.
    let held = hold(&access, "/work/inner/a.zip");
    assert_eq!(held[0].path(), Path::new("/work"));
    drop(held);
    sandbox.0.revoked.lock().unwrap().push("/work".into());
    assert!(hold(&access, "/work/inner/a.zip").is_empty());
    assert_eq!(sandbox.balance(), (1, 1));
    // The user allows it again.
    sandbox.0.revoked.lock().unwrap().clear();
    access.keep(Path::new("/work")).unwrap();
    assert_eq!(hold(&access, "/work/inner/a.zip").len(), 1);
}

#[test]
fn a_stale_bookmark_is_made_again() {
    let folder = Folder::new();
    let sandbox = Counting::default();
    let access = Access::sandboxed(sandbox.clone(), folder.file());
    sandbox.choose("/work");
    access.keep(Path::new("/work")).unwrap();
    sandbox.0.stale.lock().unwrap().push("/work".into());
    let held = hold(&access, "/work/a.zip");
    assert_eq!(held.len(), 1);
    assert_eq!(sandbox.0.bookmarks.load(Ordering::SeqCst), 2);
    drop(held);
    drop(hold(&access, "/work/a.zip"));
    assert_eq!(sandbox.0.bookmarks.load(Ordering::SeqCst), 2);
    assert_eq!(sandbox.balance(), (2, 2));
}

#[test]
fn the_folders_are_kept_for_the_next_run_until_they_are_forgotten() {
    let folder = Folder::new();
    let sandbox = Counting::default();
    sandbox.choose("/");
    let first = Access::sandboxed(sandbox.clone(), folder.file());
    let second = Access::sandboxed(sandbox.clone(), folder.file());
    first.keep(Path::new("/one")).unwrap();
    // Another running copy does not lose it.
    second.keep(Path::new("/two")).unwrap();
    let next = Access::sandboxed(sandbox.clone(), folder.file());
    assert_eq!(hold(&next, "/one/a").len(), 1);
    assert_eq!(hold(&next, "/two/a").len(), 1);

    let held = hold(&next, "/one/a");
    next.forget(Path::new("/one")).unwrap();
    assert!(next.allows(Path::new("/one"), Use::Change));
    assert!(hold(&next, "/one/a").is_empty());
    drop(held);
    let next = Access::sandboxed(sandbox.clone(), folder.file());
    assert!(hold(&next, "/one/a").is_empty());
    assert_eq!(hold(&next, "/two/a").len(), 1);
    let (starts, stops) = sandbox.balance();
    assert_eq!(starts, stops);
}

#[test]
fn the_folder_used_longest_ago_goes_first() {
    let sandbox = Counting::default();
    sandbox.choose("/");
    let access = Access::sandboxed(sandbox, None);
    for index in 0..MAX_FOLDERS {
        access.keep(Path::new(&format!("/{index}/f"))).unwrap();
    }
    drop(hold(&access, "/0/f/a.zip"));
    access.keep(Path::new("/new")).unwrap();
    assert_eq!(hold(&access, "/0/f/a.zip").len(), 1);
    assert!(hold(&access, "/1/f/a.zip").is_empty());
    assert_eq!(hold(&access, "/2/f/a.zip").len(), 1);
}

#[test]
fn a_file_of_bookmarks_that_cannot_be_read_counts_as_empty() {
    let folder = Folder::new();
    let file = folder.file().unwrap();
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let sandbox = Counting::default();
    sandbox.choose("/");
    for text in [
        "",
        "not JSON",
        "[]",
        r#"{"version":2,"folders":[]}"#,
        r#"{"version":1,"folders":[{"path":1},{},null]}"#,
    ] {
        fs::write(&file, text).unwrap();
        let access = Access::sandboxed(sandbox.clone(), folder.file());
        assert!(hold(&access, "/work/a").is_empty(), "{text}");
        access.keep(Path::new("/work")).unwrap();
        let next = Access::sandboxed(sandbox.clone(), folder.file());
        assert_eq!(hold(&next, "/work/a").len(), 1, "{text}");
    }
}

/// The panel spells the folder with its accents apart, and the archive in it
/// is named as it is on disk, through a link.
#[cfg(target_os = "macos")]
#[test]
fn a_kept_folder_is_found_by_any_spelling_and_through_a_link() {
    let folder = Folder::new();
    let (disk, apart) = ("Pr\u{fc}fung", "Pru\u{308}fung");
    fs::create_dir(folder.0.join(disk)).unwrap();
    std::os::unix::fs::symlink(disk, folder.0.join("link")).unwrap();
    let sandbox = Counting::default();
    sandbox.choose("/");
    let access = Access::sandboxed(sandbox, None);
    access.keep(&folder.0.join(apart)).unwrap();
    for name in [disk, apart, "link"] {
        // The archive need not be there yet.
        let archive = folder.0.join(name).join("new.zip");
        let held = access.hold([archive.as_path()]);
        assert_eq!(held.len(), 1, "{name}");
        assert_eq!(held[0].path(), folder.0.join(disk).canonicalize().unwrap());
    }
    assert!(access.hold([folder.0.as_path()]).is_empty());
    access.forget(&folder.0.join(apart)).unwrap();
    assert!(access.hold([folder.0.join(disk).as_path()]).is_empty());
}
