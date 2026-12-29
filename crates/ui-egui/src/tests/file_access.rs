//! Commands that need access in the App Sandbox of macOS (#634), with a
//! sandbox that only says what it refuses and counts. What macOS really
//! refuses is in docs/mac-app-store-capabilities.md.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, AtomicUsize};
use std::time::{Duration, Instant};

use arcforge_core::access::{Access, Sandbox, Started, Use};

use super::temporary_copies::script_alerts;
use super::*;
use crate::file_picker::{FilePickerFuture, FilePickerRequest, Picked};

/// What the sandbox allows: what the user named in this run, and the
/// folders a bookmark has started.
#[derive(Default)]
struct State {
    named: Mutex<Vec<PathBuf>>,
    running: Mutex<BTreeMap<(PathBuf, bool), usize>>,
    // Changing the generation revokes old bookmarks without changing the file.
    generation: AtomicU8,
    rejected: AtomicUsize,
    starts: AtomicUsize,
    stops: AtomicUsize,
}

impl State {
    fn balance(&self) -> (usize, usize) {
        (
            self.starts.load(Ordering::SeqCst),
            self.stops.load(Ordering::SeqCst),
        )
    }

    fn name(&self, path: &Path) {
        self.named.lock().unwrap().push(path.to_owned());
    }

    /// A restart: what the user named is forgotten, and bookmarks stay.
    fn restart(&self) {
        self.named.lock().unwrap().clear();
    }
}

struct FakeSandbox(Arc<State>);

impl Sandbox for FakeSandbox {
    fn refuses(&self, path: &Path, need: Use) -> bool {
        let named = self.0.named.lock().unwrap();
        let running = self.0.running.lock().unwrap();
        // The temporary folder of macOS is behind a link.
        let real = path.canonicalize().unwrap_or_else(|_| path.to_owned());
        let covers = |allowed: &Path| {
            path.starts_with(allowed)
                || real.starts_with(
                    allowed
                        .canonicalize()
                        .unwrap_or_else(|_| allowed.to_owned()),
                )
        };
        path.exists_or_has_parent()
            && !named.iter().any(|allowed| covers(allowed))
            && !running
                .keys()
                .any(|(allowed, writable)| (*writable || need == Use::Read) && covers(allowed))
    }

    fn bookmark(
        &self,
        path: &Path,
        access: arcforge_core::access::BookmarkAccess,
    ) -> io::Result<Vec<u8>> {
        let writable = u8::from(access == arcforge_core::access::BookmarkAccess::ReadWrite);
        let mut bookmark = vec![self.0.generation.load(Ordering::SeqCst), writable];
        bookmark.extend_from_slice(path.to_str().unwrap().as_bytes());
        Ok(bookmark)
    }

    fn start(&self, bookmark: &[u8]) -> io::Result<Started> {
        let (&generation, bookmark) = bookmark.split_first().unwrap();
        if generation != self.0.generation.load(Ordering::SeqCst) {
            self.0.rejected.fetch_add(1, Ordering::SeqCst);
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let (&writable, name) = bookmark.split_first().unwrap();
        let path = PathBuf::from(std::str::from_utf8(name).unwrap());
        let stopped = (path.clone(), writable != 0);
        self.0.starts.fetch_add(1, Ordering::SeqCst);
        *self
            .0
            .running
            .lock()
            .unwrap()
            .entry(stopped.clone())
            .or_default() += 1;
        let state = Arc::clone(&self.0);
        Ok(Started {
            path,
            stale: false,
            stop: Box::new(move || {
                state.stops.fetch_add(1, Ordering::SeqCst);
                let mut running = state.running.lock().unwrap();
                let count = running.get_mut(&stopped).unwrap();
                *count -= 1;
                if *count == 0 {
                    running.remove(&stopped);
                }
            }),
        })
    }
}

trait MissingPath {
    fn exists_or_has_parent(&self) -> bool;
}

impl MissingPath for Path {
    /// A missing folder is not refused: it is missing.
    fn exists_or_has_parent(&self) -> bool {
        self.exists() || self.parent().is_some_and(Path::exists)
    }
}

#[derive(Clone, Debug)]
enum Answer {
    Allow,
    /// Something else than what was asked for.
    Choose(PathBuf),
    Cancel,
}

thread_local! {
    static STATE: RefCell<Arc<State>> = RefCell::default();
    static ANSWER: RefCell<Answer> = const { RefCell::new(Answer::Allow) };
    static ASKED: RefCell<Vec<(PathBuf, String)>> = const { RefCell::new(Vec::new()) };
}

/// The native panel: what the user chooses in it is allowed from then on.
fn panel(request: &FilePickerRequest, _: AlertParent) -> Option<FilePickerFuture> {
    let question = request.access.clone().expect("a question about access");
    assert_eq!(question.button, "Allow");
    assert_eq!(request.directory.as_ref(), Some(&question.path));
    ASKED.with_borrow_mut(|asked| asked.push((question.path.clone(), question.message)));
    let chosen = match ANSWER.with_borrow(Clone::clone) {
        Answer::Allow => Some(question.path),
        Answer::Choose(path) => Some(path),
        Answer::Cancel => None,
    };
    if let Some(path) = &chosen {
        STATE.with_borrow(|state| state.name(path));
    }
    Some(Box::pin(std::future::ready(Ok(
        chosen.map(|path| Picked::paths(vec![path]))
    ))))
}

fn answer(answer: Answer) {
    ANSWER.set(answer);
}

/// The questions since the last call.
fn asked() -> Vec<(PathBuf, String)> {
    ASKED.take()
}

#[test]
fn zstd_native_dictionary_never_needs_authority_over_the_parent_folder() {
    let context = egui::Context::default();
    let (mut workspace, state) = sandboxed(&context);
    let folder = tempfile::tempdir().unwrap();
    let archive = folder.path().join("Meeting notes.txt.zst");
    fs::write(
        &archive,
        super::open_failure::zstd_fixture("zstd/with-dictionary.zst"),
    )
    .unwrap();
    state.name(&archive);
    workspace.set_desktop(Arc::new(super::open_failure::Shown::default()));
    workspace.open(archive, &context);
    finish_job(&mut workspace);
    assert!(
        workspace.file_access.is_none(),
        "asking for the parent cannot supply a dictionary"
    );
    assert!(matches!(
        workspace.open_failure,
        Some(crate::open_failure::Pending::Ask(_))
    ));
    assert!(asked().is_empty());
}

/// A workspace in a sandbox that allows nothing yet.
fn sandboxed(context: &egui::Context) -> (ArchiveWorkspace, Arc<State>) {
    let state = Arc::<State>::default();
    STATE.set(Arc::clone(&state));
    answer(Answer::Allow);
    asked();
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_folder_access(Access::sandboxed(FakeSandbox(Arc::clone(&state)), None));
    workspace.set_native_file_picker(panel);
    workspace.repaint = Some(context.clone());
    (workspace, state)
}

/// Run frames until nothing waits for access and no job runs.
fn settle(workspace: &mut ArchiveWorkspace, context: &egui::Context) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        workspace.service_native_picker(&NoNativeParent, context);
        if workspace.file_access.is_none() {
            finish_job(workspace);
            workspace.poll_relocation(context);
            if workspace.file_access.is_none()
                && workspace.relocating.is_none()
                && workspace.current.is_none()
            {
                return;
            }
        }
        assert!(Instant::now() < deadline, "the command did not finish");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Wait until everything a finished job held has ended.
fn balanced(state: &State) -> (usize, usize) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let (starts, stops) = state.balance();
        if starts == stops || Instant::now() >= deadline {
            return (starts, stops);
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Open `fixture` as the user does in a panel: the file is allowed.
fn opened(fixture: &Fixture, context: &egui::Context) -> (ArchiveWorkspace, Arc<State>) {
    let (mut workspace, state) = sandboxed(context);
    state.name(&fixture.path);
    workspace.open(fixture.path.clone(), context);
    settle(&mut workspace, context);
    assert!(workspace.document.is_some(), "{:?}", workspace.error);
    assert_eq!(asked(), [], "the file itself is allowed");
    (workspace, state)
}

fn extract_to(workspace: &mut ArchiveWorkspace, folder: &Path, context: &egui::Context) {
    workspace.review_extraction_parent(ExtractionScope::All, folder.to_owned(), false);
    workspace.start_extraction(context);
    settle(workspace, context);
}

#[test]
fn an_extraction_beside_the_archive_asks_once_for_the_folder() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let (mut workspace, state) = opened(&fixture, &context);
    let folder = fixture.directory.clone();

    answer(Answer::Cancel);
    extract_to(&mut workspace, &folder, &context);
    let name = archive_label(&folder);
    assert_eq!(
        asked(),
        [(
            folder.clone(),
            format!("Allow ArcForge to use “{name}” to extract the files there.")
        )]
    );
    assert!(workspace.extraction.open, "the options stay");
    assert!(matches!(
        workspace.extraction.state,
        ExtractionState::Editing
    ));
    assert_eq!(
        workspace.status,
        format!("Canceled. ArcForge was not allowed to use “{name}”.")
    );
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);

    // Choosing another folder is no way around it.
    let other = fixture.directory.join("other");
    fs::create_dir(&other).unwrap();
    answer(Answer::Choose(other));
    workspace.start_extraction(&context);
    settle(&mut workspace, &context);
    assert_eq!(asked().len(), 1, "one question, not one after another");
    assert!(
        workspace
            .error
            .as_ref()
            .is_some_and(|error| error.starts_with("ArcForge still cannot use")),
        "{:?}",
        workspace.error
    );

    answer(Answer::Allow);
    workspace.start_extraction(&context);
    settle(&mut workspace, &context);
    assert_eq!(asked().len(), 1);
    workspace.answer_extraction_metadata(NativeAlertAnswer::Action(0), &context);
    settle(&mut workspace, &context);
    assert_eq!(
        fs::read(folder.join("notes.txt")).unwrap(),
        b"Fixture preview\n"
    );

    // The next run has the bookmark, so it does not ask.
    state.restart();
    state.name(&fixture.path);
    fs::remove_file(folder.join("notes.txt")).unwrap();
    extract_to(&mut workspace, &folder, &context);
    assert_eq!(asked(), []);
    let (starts_before, stops_before) = balanced(&state);
    assert_eq!(starts_before, stops_before);
    workspace.answer_extraction_metadata(NativeAlertAnswer::Action(0), &context);
    settle(&mut workspace, &context);
    assert!(folder.join("notes.txt").exists());
    let (starts_after, stops_after) = balanced(&state);
    assert!(
        starts_after > starts_before,
        "the queued extraction starts the bookmark again"
    );
    assert_eq!(starts_after, stops_after);

    drop(workspace);
    let (starts, stops) = balanced(&state);
    assert!(starts > 0);
    assert_eq!(starts, stops);
}

#[test]
fn a_save_that_may_not_write_keeps_the_edits_and_the_source() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let (mut workspace, state) = opened(&fixture, &context);
    workspace.edit(EditAction::Comment("changed".into()), &context);
    settle(&mut workspace, &context);
    let source = fs::read(&fixture.path).unwrap();

    // The file was opened by the user: no question.
    let beside = fixture.directory.join("copy.zip");
    answer(Answer::Cancel);
    workspace.start_save(jobs::SaveDestination::Chosen(beside.clone()), &context);
    settle(&mut workspace, &context);
    let [(asked_for, message)] = &asked()[..] else {
        panic!("one question");
    };
    assert_eq!(asked_for, &fixture.directory);
    assert!(message.ends_with("to save “copy.zip” there."), "{message}");
    assert!(workspace.has_staged_edits());
    assert!(!beside.exists());
    assert_eq!(fs::read(&fixture.path).unwrap(), source);

    // Closing the window waits for the save, and stays open without it.
    state.restart();
    workspace.request_transition(Transition::CloseArchive, &context);
    workspace.answer_transition(Decision::Save, &context);
    assert!(workspace.hold_window_close());
    settle(&mut workspace, &context);
    let [(asked_for, message)] = &asked()[..] else {
        panic!("one question before replacing the open archive");
    };
    assert_eq!(asked_for, &fixture.path);
    assert!(message.contains("save changes to"), "{message}");
    assert!(workspace.transition.is_none());
    assert!(workspace.has_staged_edits());
    assert!(workspace.status.starts_with("The changes were not saved."));
    assert_eq!(fs::read(&fixture.path).unwrap(), source);

    state.name(&fixture.path);
    workspace.start_save(jobs::SaveDestination::ReplaceSource, &context);
    settle(&mut workspace, &context);
    assert_eq!(asked(), []);
    assert!(!workspace.has_staged_edits(), "{:?}", workspace.error);
    assert_ne!(fs::read(&fixture.path).unwrap(), source);
}

#[test]
fn a_saved_archive_keeps_a_recent_grant_for_the_published_file() {
    let fixture = Fixture::new(b"notes.txt");
    save_through_recent_archive(&fixture, &fixture.path);
}

#[cfg(unix)]
#[test]
fn saving_through_an_alias_renews_the_original_recent_entry() {
    let fixture = Fixture::new(b"notes.txt");
    let alias = fixture.directory.join("Archive Alias.zip");
    std::os::unix::fs::symlink(&fixture.path, &alias).unwrap();
    save_through_recent_archive(&fixture, &alias);
    assert!(fs::symlink_metadata(&alias).unwrap().is_symlink());
}

fn save_recent_archive(fixture: &Fixture, selected: &Path, context: &egui::Context) -> Arc<State> {
    let settings = fixture.directory.join("settings.json");
    let (mut original, state) = sandboxed(context);
    original.set_folder_access(Access::sandboxed_for_settings(
        FakeSandbox(Arc::clone(&state)),
        Some(&settings),
    ));
    original.load_settings(settings, context);
    state.name(&fixture.path);
    original.open(selected.to_owned(), context);
    settle(&mut original, context);
    original.save_opened_recent_archive(context);
    drop(original);
    state.restart();

    state
}

/// Relaunch with a fresh access manager. Only the on-disk grant survives.
fn launch_with_recent_archive(
    fixture: &Fixture,
    selected: &Path,
    context: &egui::Context,
    state: &Arc<State>,
) -> (ArchiveWorkspace, Access) {
    let settings = fixture.directory.join("settings.json");
    let access = Access::sandboxed_for_settings(FakeSandbox(Arc::clone(state)), Some(&settings));
    let mut reopened = ArchiveWorkspace::default();
    reopened.set_folder_access(access.clone());
    reopened.set_native_file_picker(panel);
    reopened.load_settings(settings, context);
    assert_eq!(reopened.recent_archives, [selected.to_owned()]);
    assert!(!access.allows(&fixture.path, Use::Read));
    (reopened, access)
}

fn reopen_through_recent_archive(
    fixture: &Fixture,
    selected: &Path,
    context: &egui::Context,
) -> (ArchiveWorkspace, Arc<State>, Access) {
    let state = save_recent_archive(fixture, selected, context);
    let (mut reopened, access) = launch_with_recent_archive(fixture, selected, context, &state);
    reopened.open(selected.to_owned(), context);
    settle(&mut reopened, context);
    assert!(reopened.document.is_some(), "{:?}", reopened.error);
    assert!(access.allows(&fixture.path, Use::Read));
    assert!(!access.allows(&fixture.path, Use::Save));
    assert!(!access.allows(&fixture.directory, Use::Read));

    (reopened, state, access)
}

#[cfg(target_os = "macos")]
#[test]
fn macos_replacement_refusal_keeps_the_original_source_and_selection() {
    use std::os::unix::fs::PermissionsExt as _;
    let context = egui::Context::default();
    let previous = Fixture::new(b"notes.txt");
    let incoming = Fixture::new(b"report.txt");
    let (mut workspace, state) = sandboxed(&context);
    state.name(&previous.path);
    workspace.open(previous.path.clone(), &context);
    settle(&mut workspace, &context);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    let owner = workspace.document.clone().unwrap();
    let original = fs::metadata(&incoming.path).unwrap().permissions();
    fs::set_permissions(&incoming.path, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::File::open(&incoming.path).is_ok() {
        fs::set_permissions(&incoming.path, original).unwrap();
        return;
    }
    answer(Answer::Cancel);
    workspace.open(incoming.path.clone(), &context);
    finish_job(&mut workspace);
    fs::set_permissions(&incoming.path, original).unwrap();
    assert!(
        workspace
            .archive_window_paths()
            .any(|path| path == incoming.path)
    );
    settle(&mut workspace, &context);
    let requests = asked();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].0.canonicalize().unwrap(),
        incoming.path.canonicalize().unwrap()
    );
    assert!(Arc::ptr_eq(workspace.document.as_ref().unwrap(), &owner));
    assert!(workspace.preview.is_some());
    assert_eq!(workspace.selected, Some(0));
    assert!(
        !workspace
            .archive_window_paths()
            .any(|path| path == incoming.path)
    );
    workspace.ask_access(
        [crate::file_access::Need::read_folder(
            &previous.directory,
            "browse files",
        )],
        None,
        |_, _, _| {},
    );
    assert!(workspace.file_access_pending());
    assert!(
        !workspace
            .archive_window_paths()
            .any(|path| path == incoming.path)
    );
}

#[cfg(unix)]
#[test]
fn a_revoked_recent_file_needs_fresh_consent_for_that_file_only() {
    use std::os::unix::fs::PermissionsExt as _;

    let context = egui::Context::default();
    let fixture = Fixture::new(b"Ledger.txt");
    let file = &fixture.path;
    let before = fs::read(file).unwrap();
    let state = save_recent_archive(&fixture, file, &context);
    state.generation.store(1, Ordering::SeqCst);
    let permissions = fs::metadata(file).unwrap().permissions();
    let (mut workspace, access) = launch_with_recent_archive(&fixture, file, &context, &state);

    for consent in [Answer::Cancel, Answer::Allow] {
        let canceled = matches!(consent, Answer::Cancel);
        // A bookmark can fail for a file the process can still read.
        // Match a real denial on the first read, before the picker answers.
        fs::set_permissions(file, fs::Permissions::from_mode(0o000)).unwrap();
        if fs::File::open(file).is_ok() {
            fs::set_permissions(file, permissions.clone()).unwrap();
            return; // Root can read the fixture regardless of its mode.
        }
        answer(consent);
        #[cfg(target_os = "macos")]
        workspace.open_recent_archive(file.clone(), &context);
        #[cfg(not(target_os = "macos"))]
        workspace.open(file.clone(), &context);
        finish_job(&mut workspace);
        fs::set_permissions(file, permissions.clone()).unwrap();
        settle(&mut workspace, &context);
        let [(requested, _)] = &asked()[..] else {
            panic!("each attempt needs a new grant for the same file");
        };
        assert_eq!(
            requested.canonicalize().unwrap(),
            file.canonicalize().unwrap()
        );
        assert_eq!(
            workspace.document.is_none(),
            canceled,
            "{:?}",
            workspace.error
        );
        assert_eq!(access.allows(file, Use::Read), !canceled);
        assert!(!access.allows(&fixture.directory, Use::Read));
        assert_eq!(fs::read(file).unwrap(), before);
    }
    assert!(state.rejected.load(Ordering::SeqCst) > 0);
    workspace.save_opened_recent_archive(&context);
    drop(workspace);
    drop(access);
    state.restart();

    answer(Answer::Cancel);
    let (mut next, access) = launch_with_recent_archive(&fixture, file, &context, &state);
    next.open(file.clone(), &context);
    settle(&mut next, &context);
    assert_eq!(asked(), []);
    assert!(next.document.is_some(), "{:?}", next.error);
    assert!(access.allows(file, Use::Read));
    assert!(!access.allows(&fixture.directory, Use::Read));
    drop(next);
    let (starts, stops) = balanced(&state);
    assert!(starts > 0);
    assert_eq!(starts, stops);
    assert!(!access.allows(file, Use::Read));
    assert_eq!(fs::read(file).unwrap(), before);
}

#[test]
fn the_recent_file_grant_spans_nested_navigation_and_canceled_preview_cleanup() {
    let context = egui::Context::default();
    let fixture = Fixture::new(b"unused.txt");
    let inner = stored_zip_entries(&[(b"notes.txt", b"from the child")]);
    let original =
        stored_zip_entries(&[(b"inner.zip", &inner), (b"parent.txt", b"from the parent")]);
    fs::write(&fixture.path, &original).unwrap();
    let (mut workspace, state, access) =
        reopen_through_recent_archive(&fixture, &fixture.path, &context);

    let child = workspace.document.as_ref().unwrap().snapshot.entries[0].id;
    workspace.open_entry_as_archive(child, &context);
    settle(&mut workspace, &context);
    assert_eq!(workspace.levels.depth(), 1, "{}", workspace.status);
    let note = workspace.document.as_ref().unwrap().snapshot.entries[0].id;
    workspace.select_row_key(&RowKey::Entry(note), egui::Modifiers::NONE, &context);
    settle(&mut workspace, &context);
    assert_eq!(workspace.preview.as_ref().unwrap().preview.entry_id, note);
    assert!(access.allows(&fixture.path, Use::Read));
    assert!(!access.allows(&fixture.directory, Use::Read));
    workspace.dispatch_command(WorkspaceCommand::GoBack, &context);
    settle(&mut workspace, &context);
    assert_eq!(workspace.levels.depth(), 0);

    // Keep the worker's request alive after Close cancels its preview.
    let parent = workspace.document.as_ref().unwrap().snapshot.entries[1].id;
    let (worker, requests, _replies) = Worker::test_channels();
    workspace.worker = Some(worker);
    workspace.select_row_key(&RowKey::Entry(parent), egui::Modifiers::NONE, &context);
    let preview = requests.try_recv().expect("the parent preview started");
    assert!(matches!(preview.task, Task::Preview { entry, .. } if entry == parent));
    workspace.close_document();
    assert!(workspace.document.is_none());
    assert!(preview.cancel.is_cancelled());
    assert!(access.allows(&fixture.path, Use::Read));
    assert!(!access.allows(&fixture.path, Use::Save));
    assert_eq!(asked(), []);

    drop(preview);
    let (starts, stops) = balanced(&state);
    assert!(starts > 0);
    assert_eq!(starts, stops);
    assert!(!access.allows(&fixture.path, Use::Read));
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

fn save_through_recent_archive(fixture: &Fixture, selected: &Path) {
    let settings = fixture.directory.join("settings.json");
    let context = egui::Context::default();
    let (mut reopened, state, access) = reopen_through_recent_archive(fixture, selected, &context);
    let before = fs::read(&fixture.path).unwrap();
    reopened.edit(EditAction::Comment("saved after relaunch".into()), &context);
    settle(&mut reopened, &context);
    answer(Answer::Cancel);
    reopened.start_save(jobs::SaveDestination::ReplaceSource, &context);
    settle(&mut reopened, &context);
    assert!(reopened.has_staged_edits());
    assert_eq!(fs::read(&fixture.path).unwrap(), before);
    let [(path, _)] = &asked()[..] else {
        panic!("one question for the file opened with read-only access");
    };
    assert_eq!(
        path.canonicalize().unwrap(),
        fixture.path.canonicalize().unwrap()
    );
    answer(Answer::Allow);
    reopened.start_save(jobs::SaveDestination::ReplaceSource, &context);
    settle(&mut reopened, &context);
    assert!(!reopened.has_staged_edits(), "{:?}", reopened.error);
    assert_ne!(fs::read(&fixture.path).unwrap(), before);
    let published = Arc::clone(&reopened.document.as_ref().unwrap().source);
    assert!(access.allows(&fixture.path, Use::Read));
    reopened.save_opened_recent_archive(&context);
    drop(reopened);
    state.restart();

    assert!(!access.allows(&fixture.path, Use::Read));
    assert_eq!(
        arcforge_core::settings::Settings::load(&settings)
            .unwrap()
            .recent_archives(),
        [selected.to_owned()]
    );
    let grant = access.hold_recent_archive(selected);
    assert!(
        grant.is_some(),
        "the next launch can reopen the committed file"
    );
    assert!(access.allows(&fixture.path, Use::Read));
    assert!(!access.allows(&fixture.directory, Use::Read));
    drop(grant);
    let (starts, stops) = balanced(&state);
    assert_eq!(starts, stops);

    let moved = fixture.directory.join("published.zip");
    fs::rename(&fixture.path, &moved).unwrap();
    fs::copy(&moved, &fixture.path).unwrap();
    // Even temporary authorization for the replacement path cannot turn it
    // into the file published by this save.
    state.name(&fixture.path);
    assert!(
        access
            .renew_recent_archive_after_save(&published, selected)
            .is_none()
    );
}

#[test]
fn a_move_into_a_folder_asks_for_it() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let (mut workspace, state) = opened(&fixture, &context);
    let folder = fixture.directory.join("Archive Folder");
    fs::create_dir(&folder).unwrap();
    answer(Answer::Cancel);
    workspace.move_into(folder.clone(), &context);
    settle(&mut workspace, &context);
    assert_eq!(
        asked(),
        [(
            folder.clone(),
            "Allow ArcForge to use “Archive Folder” to move the archive there.".to_owned()
        )]
    );
    assert!(fixture.path.exists());
    assert!(workspace.document.is_some());

    answer(Answer::Allow);
    workspace.move_into(folder.clone(), &context);
    settle(&mut workspace, &context);
    assert!(folder.join("fixture.zip").exists(), "{:?}", workspace.error);
    assert!(workspace.document.is_some(), "{:?}", workspace.error);
    drop(workspace);
    let (starts, stops) = balanced(&state);
    assert_eq!(starts, stops);
}

/// The fake cannot refuse an open, so the file's permissions do, and the
/// answer of the panel gives them back.
#[cfg(unix)]
#[test]
fn a_typed_path_asks_for_the_file() {
    use std::os::unix::fs::PermissionsExt as _;
    let fixture = Fixture::new(b"entry.txt");
    let mode = |mode| {
        fs::set_permissions(&fixture.path, fs::Permissions::from_mode(mode)).unwrap();
    };
    mode(0);
    if fs::File::open(&fixture.path).is_ok() {
        return; // root reads everything
    }
    let context = egui::Context::default();
    let (mut workspace, _state) = sandboxed(&context);
    let alerts = Arc::new(Mutex::new(0));
    let counted = Arc::clone(&alerts);
    workspace.set_native_alerts(Box::new(move |_, _| {
        *counted.lock().unwrap() += 1;
        Box::pin(std::future::ready(NativeAlertAnswer::Cancel))
    }));
    answer(Answer::Cancel);
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    settle(&mut workspace, &context);
    assert_eq!(
        asked(),
        [(
            fixture.path.clone(),
            "Allow ArcForge to open “fixture.zip”.".to_owned()
        )]
    );
    assert!(workspace.document.is_none());
    assert_eq!(
        workspace.status,
        "“fixture.zip” was not opened: ArcForge is not allowed to read it."
    );
    assert_eq!(*alerts.lock().unwrap(), 0, "the user knows why");

    answer(Answer::Allow);
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    mode(0o600);
    settle(&mut workspace, &context);
    assert_eq!(asked().len(), 1);
    assert!(workspace.document.is_some(), "{:?}", workspace.error);
}

/// A RAR set whose later volumes are missing at first: the open fails as it
/// does when the sandbox refuses them.
#[test]
fn the_other_volumes_of_a_set_ask_for_their_folder() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/rars/rar50");
    let fixture = Fixture::new(b"unused.txt");
    let volume = |number| format!("multivol.part{number}.rar");
    let first = fixture.directory.join(volume(1));
    fs::copy(fixtures.join(volume(1)), &first).unwrap();
    let context = egui::Context::default();
    let (mut workspace, state) = sandboxed(&context);
    let alerts = script_alerts(&mut workspace, &[]);
    workspace.set_native_file_picker(panel);
    state.name(&first);

    // Without the folder the alert can still choose each volume.
    answer(Answer::Cancel);
    workspace.open(first.clone(), &context);
    finish_job(&mut workspace);
    settle(&mut workspace, &context);
    workspace.service_native_picker(&NoNativeParent, &context);
    let [(asked_for, message)] = &asked()[..] else {
        panic!("one question");
    };
    assert_eq!(asked_for, &fixture.directory);
    assert!(
        message.ends_with("to open the other files of “multivol.part1.rar”."),
        "{message}"
    );
    assert_eq!(alerts.lock().unwrap().len(), 1);

    answer(Answer::Allow);
    workspace.open(first, &context);
    finish_job(&mut workspace);
    for number in 2..=3 {
        fs::copy(
            fixtures.join(volume(number)),
            fixture.directory.join(volume(number)),
        )
        .unwrap();
    }
    settle(&mut workspace, &context);
    assert_eq!(asked().len(), 1);
    assert!(
        workspace.document.is_some(),
        "{} {:?}",
        workspace.status,
        alerts.lock().unwrap().last()
    );

    // After a restart the kept folder is enough, and the document has it
    // for as long as it is open.
    drop(workspace);
    state.restart();
    let (mut workspace, state) = {
        let mut workspace = ArchiveWorkspace::default();
        let access = Access::sandboxed(FakeSandbox(Arc::clone(&state)), None);
        access.keep(&fixture.directory).unwrap();
        workspace.set_folder_access(access);
        workspace.set_native_file_picker(panel);
        (workspace, state)
    };
    let before = balanced(&state).0;
    workspace.open(fixture.directory.join(volume(1)), &context);
    settle(&mut workspace, &context);
    assert!(workspace.document.is_some(), "{:?}", workspace.error);
    assert_eq!(asked(), []);
    let (starts, stops) = state.balance();
    assert!(starts > before);
    assert_eq!(starts, stops + 1, "the document holds its folder");
    workspace.close(&context);
    drop(workspace);
    let (starts, stops) = balanced(&state);
    assert_eq!(starts, stops);
}

/// A list of a Valve game opens without its data files. In the sandbox they
/// are out of reach, and the open archive asks for the folder, once.
#[cfg(target_os = "macos")]
#[test]
fn an_archive_that_opens_without_its_other_files_asks_for_their_folder() {
    use std::os::unix::fs::PermissionsExt as _;

    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../research/game-archives/fixtures");
    let fixture = Fixture::new(b"unused.txt");
    let folder = fixture.directory.clone();
    for name in ["v1_dir.vpk", "v1_000.vpk", "v1_001.vpk"] {
        fs::copy(fixtures.join(name), folder.join(name)).unwrap();
    }
    let list = folder.join("v1_dir.vpk");
    let mode = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
    let context = egui::Context::default();
    let (mut workspace, state) = sandboxed(&context);
    let alerts = script_alerts(&mut workspace, &[]);
    workspace.set_native_file_picker(panel);
    state.name(&list);

    mode(0o300);
    answer(Answer::Cancel);
    workspace.open(list.clone(), &context);
    settle(&mut workspace, &context);
    let [(asked_for, message)] = &asked()[..] else {
        panic!("one question");
    };
    assert_eq!(asked_for, &folder);
    assert!(
        message.ends_with("to open the other files of “v1_dir.vpk”."),
        "{message}"
    );
    // Cancel leaves the list open, and says no more.
    assert!(
        workspace
            .document
            .as_ref()
            .unwrap()
            .snapshot
            .folder_refused()
    );
    assert!(alerts.lock().unwrap().is_empty());

    answer(Answer::Allow);
    workspace.open(list.clone(), &context);
    finish_job(&mut workspace);
    mode(0o700);
    settle(&mut workspace, &context);
    assert_eq!(asked().len(), 1);
    let document = workspace.document.as_ref().unwrap();
    assert!(!document.snapshot.folder_refused());
    assert!(document.snapshot.warnings.is_empty());

    // With the folder allowed and still out of reach there is no second
    // question, and no endless opening.
    mode(0o300);
    answer(Answer::Allow);
    workspace.open(list, &context);
    settle(&mut workspace, &context);
    mode(0o700);
    assert!(asked().len() <= 1);
    assert!(workspace.document.is_some());
}

#[cfg(unix)]
#[test]
fn a_refused_place_closes_again_without_an_answer() {
    use std::os::unix::fs::PermissionsExt as _;
    let fixture = Fixture::new(b"entry.txt");
    let place = fixture.directory.join("Downloads");
    fs::create_dir(&place).unwrap();
    fs::write(place.join("a.zip"), b"").unwrap();
    let mode = |mode| fs::set_permissions(&place, fs::Permissions::from_mode(mode)).unwrap();
    mode(0);
    if fs::read_dir(&place).is_ok() {
        return; // root reads everything
    }
    let context = egui::Context::default();
    let (mut workspace, state) = sandboxed(&context);
    let mut browser = FilesystemBrowser::without_platform_places(context.clone()).unwrap();
    browser.set_access(workspace.access.clone());
    workspace.filesystem = Some(browser);
    workspace.filesystem_startup_expanded = true;
    let show = |workspace: &mut ArchiveWorkspace| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            workspace.poll_filesystem_favorites();
            if workspace.file_access.is_some() {
                // The answer of the panel also gives the permissions back.
                if matches!(ANSWER.with_borrow(Clone::clone), Answer::Allow) {
                    mode(0o700);
                }
                workspace.service_native_picker(&NoNativeParent, &context);
            }
            let pending = workspace.filesystem.as_ref().unwrap().pending(&place);
            if !pending && workspace.file_access.is_none() && workspace.opened_place.is_none() {
                return;
            }
            assert!(Instant::now() < deadline, "Files did not settle");
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    let question = (
        place.clone(),
        "Allow ArcForge to use “Downloads” to show the archives in it.".to_owned(),
    );

    answer(Answer::Cancel);
    workspace.toggle_place(place.clone());
    show(&mut workspace);
    assert_eq!(asked(), std::slice::from_ref(&question));
    assert!(!workspace.expanded_places.contains(&place));

    // Opening it again asks again, and then lists it.
    answer(Answer::Allow);
    workspace.toggle_place(place.clone());
    show(&mut workspace);
    assert_eq!(asked(), std::slice::from_ref(&question));
    let listing = workspace.filesystem.as_ref().unwrap().listing(&place);
    let listing = listing.unwrap();
    assert!(!listing.refused, "{:?}", listing.error);
    assert_eq!(listing.entries.len(), 1);

    // The next run lists it with the bookmark.
    state.restart();
    workspace.refresh_place(place.clone());
    show(&mut workspace);
    assert_eq!(asked(), []);
    let (starts, stops) = balanced(&state);
    assert_eq!(starts, stops);
}

#[test]
fn another_archive_takes_precedence_over_the_question() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let (mut workspace, state) = opened(&fixture, &context);
    workspace.review_extraction_parent(ExtractionScope::All, fixture.directory.clone(), false);
    workspace.start_extraction(&context);
    assert!(workspace.native_picker_pending());
    state.name(&fixture.directory);
    workspace.open_document(fixture.path.clone(), &context);
    settle(&mut workspace, &context);
    assert_eq!(asked(), []);
    assert!(!workspace.extraction.open);
    assert!(!fixture.directory.join("entry.txt").exists());
}

#[test]
fn a_canceled_access_request_does_not_open_a_picker() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let (mut workspace, _) = opened(&fixture, &context);
    let cancel = CancellationToken::new();
    let (answer, received) = std::sync::mpsc::channel();
    workspace.ask_access(
        [crate::file_access::Need::change_folder(
            &fixture.directory,
            "extract the dropped files",
        )],
        Some(cancel.clone()),
        move |_, allowed, _| answer.send(allowed).unwrap(),
    );
    cancel.cancel();
    settle(&mut workspace, &context);
    assert!(!received.try_recv().unwrap());
    assert_eq!(asked(), []);
}

#[test]
fn the_other_editions_ask_nothing_and_start_at_once() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_file_picker(panel);
    asked();
    workspace.review_extraction_parent(ExtractionScope::All, fixture.directory.clone(), false);
    workspace.start_extraction(&context);
    assert!(workspace.file_access.is_none());
    workspace.answer_extraction_metadata(NativeAlertAnswer::Action(0), &context);
    let (job, _) = workspace
        .extraction
        .job
        .expect("the job starts in the same frame");
    assert_eq!(
        workspace.operations.state(job),
        Some(arcforge_core::jobs::JobState::Running)
    );
    finish_job(&mut workspace);
    assert!(fixture.directory.join("notes.txt").exists());
    assert_eq!(asked(), []);
}

/// The files were chosen, and the folder beside them was not. One question
/// comes before anything looks into the folder, and none for a free name.
#[test]
fn a_new_archive_asks_once_for_the_folder_beside_its_files() {
    use crate::forms::FormWindow;
    use crate::new_archive::{Step, page_key as key};
    use arcforge_form::FormEvent;

    let directory = tempfile::tempdir().unwrap();
    let folder = directory.path().join("Trip");
    fs::create_dir(&folder).unwrap();
    let notes = folder.join("notes.txt");
    fs::write(&notes, b"hello").unwrap();
    let context = egui::Context::default();
    let (mut workspace, state) = sandboxed(&context);
    state.name(&notes);
    let send = |workspace: &mut ArchiveWorkspace, event| {
        workspace.apply_form_event(FormWindow::NewArchive, event, &context);
        for _ in 0..4 {
            settle(workspace, &context);
        }
    };
    let create = |workspace: &mut ArchiveWorkspace| {
        workspace.dispatch_command(WorkspaceCommand::NewArchive, &context);
        send(workspace, FormEvent::Files(vec![notes.clone()]));
        send(workspace, FormEvent::Finish);
    };

    answer(Answer::Cancel);
    create(&mut workspace);
    assert_eq!(
        asked(),
        [(
            folder.clone(),
            "Allow ArcForge to use “Trip” to save “notes.txt.zip” there.".to_owned()
        )]
    );
    let form = workspace.new_archive_form().expect("the window stays");
    assert_eq!(form.page, Step::Save as usize);
    assert_eq!(
        form.row(key::PROBLEM).map(|row| row.label.as_str()),
        Some("ArcForge may not write there. Choose another folder.")
    );
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);

    answer(Answer::Allow);
    send(&mut workspace, FormEvent::Finish);
    assert_eq!(asked().len(), 1);
    assert!(
        folder.join("notes.txt.zip").exists(),
        "{:?}",
        workspace.error
    );
    // The name is taken now. Another one in the same folder needs no question.
    script_alerts(&mut workspace, &[NativeAlertAnswer::Action(0)]);
    workspace.set_native_file_picker(panel);
    create(&mut workspace);
    assert_eq!(asked(), []);
    assert!(
        folder.join("notes.txt (1).zip").exists(),
        "{:?}",
        workspace.error
    );
}
