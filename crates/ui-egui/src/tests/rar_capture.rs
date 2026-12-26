//! Scenes 70 to 81, 87 and 88 reach their ready state with the real RAR
//! fixtures and a compressed TAR, scenes 105 and
//! 118 hold a running open, scene 94 shows its Separate Outputs review and
//! scene 155 its review of a folder with links, so a native capture run
//! only has to add the pixels.

use std::future::Future;
use std::io::Write as _;
use std::pin::Pin;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::task::Poll;

use arcforge_core::archive::rar::{RAR_CREATE_POLICY, SOLID_RAR4_WARNING};

use super::large_open::ustar;
use super::open_failure::{Apps, Shown};
use super::*;
use crate::filesystem::FilesystemBrowser;
use crate::native_capture::{LONG_TAR_FIXTURE, ReadyFilesSidebar, ReadyScene, Scene};
use crate::new_archive::platform_case;
use crate::{PasswordAnswer, PasswordRequest};

/// `labels` as this platform writes New Archive's.
fn cased(labels: &[&str]) -> Vec<String> {
    labels.iter().map(|label| platform_case(label)).collect()
}

/// A folder for the scenes, outside the temporary folder because Files
/// does not pin a temporary location: next to the test executable, in the
/// build directory.
struct PinnableDirectory(PathBuf);

impl PinnableDirectory {
    fn new(name: &str) -> Self {
        let executable = std::env::current_exe().unwrap();
        let path = executable.parent().unwrap().join(format!(
            "arcforge-{name}-{}-{}",
            std::process::id(),
            NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed)
        ));
        assert!(
            !path.starts_with(std::env::temp_dir()),
            "Files does not pin {}: build the tests outside the temporary folder",
            path.display()
        );
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for PinnableDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Scene 87's PAX TAR in gzip, made from a folder outside the capture
/// folder, so Files lists the archive and no extra folder.
fn write_tar_fixture(path: &Path) {
    use arcforge_core::archive::tar::TarWriteOptions;
    use arcforge_core::archive::{
        CancellationToken, CreateFormat, CreateOptions, InputLimits, StreamLimits, create_archive,
        plan_new_archive_inputs,
    };
    let source = tempfile::tempdir().unwrap();
    let root = source.path().join("Field Notes");
    fs::create_dir_all(root.join("Data")).unwrap();
    fs::write(
        root.join("Data/readings.csv"),
        b"time,depth\n09:00,4.2\n09:30,4.6\n",
    )
    .unwrap();
    fs::write(root.join("About.txt"), b"Field notes from the station.\n").unwrap();
    // The TAR records each file's mode, which the test checks; a file the
    // test writes would take it from the umask.
    #[cfg(unix)]
    for file in ["Data/readings.csv", "About.txt"] {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(root.join(file), fs::Permissions::from_mode(0o644)).unwrap();
    }
    let inputs = plan_new_archive_inputs(
        &[root],
        &InputLimits::from(&StreamLimits::default()),
        &CancellationToken::new(),
    )
    .unwrap();
    let options = CreateOptions {
        format: CreateFormat::Tar(TarWriteOptions::default()),
        ..CreateOptions::default()
    };
    create_archive(
        &inputs,
        path,
        &options,
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
}

/// Files with only the folders the test pins, as the desktop starts it.
fn files_sidebar(workspace: &mut ArchiveWorkspace, context: &egui::Context) {
    workspace.filesystem =
        Some(FilesystemBrowser::without_platform_places(context.clone()).unwrap());
    workspace.filesystem_initialized = true;
}

/// The files besides the RAR fixtures that the capture folder holds by
/// scene 79: the XZ stream and its plain input, ZIP archives, and the
/// harness's records, images and logs. Files lists by the name alone.
fn write_capture_folder_files(directory: &Path) {
    for (name, bytes) in [
        ("Agenda.txt", &b"Synthetic meeting agenda.\n"[..]),
        ("Agenda.txt.xz", b"\xfd7zXZ\0"),
        ("capture-run.json", b"{}\n"),
        ("app.stderr.log", b""),
        ("78-rar-saved-copy-native-window.png", b"\x89PNG"),
    ] {
        fs::write(directory.join(name), bytes).unwrap();
    }
    for name in ["Damaged.zip", "workspace-demo.zip"] {
        fs::write(directory.join(name), stored_zip(b"unused.txt", b"unused\n")).unwrap();
    }
}

/// A TAR in gzip that decodes to 16 MiB of text that compresses about 3:1.
fn long_tar_gz() -> Vec<u8> {
    let mut state = 1_u32;
    let text: Vec<u8> = (0..1 << 20)
        .flat_map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            format!("station,{:07}\n", state >> 9).into_bytes()
        })
        .collect();
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder
        .write_all(&ustar(&[("Readings.csv", &text)]))
        .unwrap();
    encoder.finish().unwrap()
}

/// Drive scene 79 at `size` until it is ready.
fn files_sidebar_ready(
    context: &egui::Context,
    workspace: &mut ArchiveWorkspace,
    size: egui::Vec2,
    saved_copy: &Path,
) -> ReadyFilesSidebar {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    for frame in 0.. {
        native_workspace_frame(context, workspace, size, frame, Vec::new());
        match workspace.prepare_files_sidebar_capture(context, saved_copy) {
            Ok(Some(ReadyScene::FilesSidebar(ready))) => return ready,
            Ok(Some(other)) => panic!("scene 79 reported {other:?}"),
            Ok(None) => {}
            Err(error) => panic!("79-files-sidebar-archives: {error}"),
        }
        assert!(
            std::time::Instant::now() < deadline,
            "scene 79 did not become ready"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    unreachable!()
}

/// An alert that stays open until the test answers it, as a native one does.
struct Pending(Arc<Mutex<Option<NativeAlertAnswer>>>);

impl Future for Pending {
    type Output = NativeAlertAnswer;

    fn poll(self: Pin<&mut Self>, _: &mut std::task::Context<'_>) -> Poll<NativeAlertAnswer> {
        self.0
            .lock()
            .unwrap()
            .take()
            .map_or(Poll::Pending, Poll::Ready)
    }
}

/// A password prompt that stays open until the test cancels it.
struct PromptUntilCanceled(Arc<AtomicBool>);

impl Future for PromptUntilCanceled {
    type Output = PasswordAnswer;

    fn poll(self: Pin<&mut Self>, _: &mut std::task::Context<'_>) -> Poll<PasswordAnswer> {
        if self.0.swap(false, Ordering::AcqRel) {
            Poll::Ready(PasswordAnswer::Cancel)
        } else {
            Poll::Pending
        }
    }
}

/// The wrong password scene 81 opens with; nothing shown may contain it.
const WRONG_PASSWORD: &str = "capture-wrong";

/// Where scene 80's archive starts: after a program of this many bytes.
const SFX_STUB_BYTES: usize = 4_096;

/// The program xtask writes in front of the Field Notes RAR for scene 80:
/// the first bytes of a Windows program, then zeros. It is not a RAR
/// self-extractor module and holds no RAR signature.
fn sfx_stub() -> Vec<u8> {
    program_stub(SFX_STUB_BYTES)
}

/// The same with zeros to `length` bytes, as xtask writes scene 105's.
fn program_stub(length: usize) -> Vec<u8> {
    let mut stub = vec![0; length];
    stub[..2].copy_from_slice(b"MZ");
    stub[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
    stub[0x80..0x84].copy_from_slice(b"PE\0\0");
    stub
}

fn hex_bytes(text: &str) -> Vec<u8> {
    let hex: String = text.split_whitespace().collect();
    (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect()
}

/// Scene 94 (#379) starts from scene 69's clean stream: the capture makes
/// each input its own output and chooses gzip files at level 6 before
/// either review is presented. The observer's Cancel writes nothing, and
/// scene 70 opens its RAR in place of the stream.
#[test]
fn separate_streams_scene_reviews_a_gzip_file_and_skips_the_folder() {
    use arcforge_core::archive::stream::{StreamFormat, StreamWriteOptions};
    use arcforge_core::archive::{
        CancellationToken, CreateFormat, CreateOptions, InputLimits, StreamLimits, create_archive,
        plan_new_archive_inputs,
    };
    let folder = tempfile::tempdir().unwrap();
    let directory = folder.path();
    let agenda = directory.join("Agenda.txt");
    fs::write(&agenda, b"Synthetic meeting agenda.\n").unwrap();
    let input = directory.join("Station Log");
    fs::create_dir(&input).unwrap();
    fs::write(input.join("notes.txt"), b"Calm sea.\n").unwrap();
    fs::write(
        directory.join("Field Notes.rar"),
        hex_bytes(include_str!(
            "../../../../tests/fixtures/rar-field-notes.hex"
        )),
    )
    .unwrap();
    let stream = directory.join("Agenda.txt.xz");
    let inputs = plan_new_archive_inputs(
        std::slice::from_ref(&agenda),
        &InputLimits::from(&StreamLimits::default()),
        &CancellationToken::new(),
    )
    .unwrap();
    let options = CreateOptions {
        format: CreateFormat::Stream(StreamWriteOptions {
            format: StreamFormat::Xz,
            level: 0,
        }),
        ..CreateOptions::default()
    };
    create_archive(
        &inputs,
        &stream,
        &options,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    let saved_copy = directory.join("workspace-demo-edited.zip");

    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    files_sidebar(&mut workspace, &context);
    let answer = Arc::new(Mutex::new(None));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (slot, recorder) = (answer.clone(), asked.clone());
    workspace.set_native_alerts(Box::new(move |alert, _| {
        recorder.lock().unwrap().push(alert.question.clone());
        Box::pin(Pending(slot.clone()))
    }));
    let mut frame = 0;
    let mut run = |workspace: &mut ArchiveWorkspace, scene: Scene, preparing: bool| {
        native_workspace_frame(
            &context,
            workspace,
            egui::vec2(1280.0, 800.0),
            frame,
            Vec::new(),
        );
        frame += 1;
        let prepared = if preparing {
            workspace
                .prepare_native_capture(scene, &context, &saved_copy)
                .unwrap_or_else(|error| panic!("{}: {error}", scene.name()))
        } else {
            None
        };
        if prepared.is_none()
            && workspace.capture_creation_destination(scene, preparing, &saved_copy, &context)
        {
            workspace.service_native_picker(&NoNativeParent, &context);
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
        prepared
    };
    workspace.open(stream.clone(), &context);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while workspace.document.is_none() || workspace.current.is_some() {
        run(&mut workspace, Scene::NewStreamCreated, false);
        assert!(
            std::time::Instant::now() < deadline,
            "the stream did not open"
        );
    }

    let ready = loop {
        if let Some(ready) = run(&mut workspace, Scene::SeparateStreamsReview, true) {
            break ready;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "scene 94 did not become ready"
        );
    };
    let ReadyScene::NewArchive(review) = ready else {
        panic!("scene 94 must report the New Archive record");
    };
    assert_eq!(review.archive_name, "Agenda.txt.xz");
    assert!(!review.document_dirty && review.error.is_none());
    let alert = review.alert.expect("scene 94 shows an alert");
    assert_eq!(alert.question, platform_case("Review New Compressed Files"));
    assert_eq!(alert.kind, "warning");
    assert_eq!(
        alert.actions,
        cased(&["Use Eligible Items…", "Add More Inputs…", "Options…"])
    );
    assert_eq!(
        review.options,
        cased(&["Format…", "Compression…", "Volumes…", "Combine in One ZIP…"])
    );
    let rows = format!("{}\n{}", alert.detail, alert.details.unwrap_or_default());
    for text in [
        "gzip level 6 · Each file on its own, without a ZIP",
        "1 item will be skipped.",
        "A selected folder is skipped: each gzip file holds one file.",
        "Agenda.txt.gz",
        "Station Log/ · Skip · is a folder, and a compressed file holds one file",
    ] {
        assert!(rows.contains(text), "{text}: {rows}");
    }
    // Only the review reached the screen: the capture answered the ZIP
    // review, its options and the format and level steps first.
    assert_eq!(
        *asked.lock().unwrap(),
        cased(&["Review New Compressed Files"])
    );

    *answer.lock().unwrap() = Some(NativeAlertAnswer::Cancel);
    for _ in 0..8 {
        run(&mut workspace, Scene::SeparateStreamsReview, false);
    }
    assert!(workspace.new_archive.is_none());
    assert!(!directory.join("Agenda.txt.gz").exists());
    assert!(!directory.join("Station Log.gz").exists());

    let ready = loop {
        if let Some(ready) = run(&mut workspace, Scene::RarEntry, true) {
            break ready;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "scene 70 did not become ready"
        );
    };
    let ReadyScene::Rar(entry) = ready else {
        panic!("scene 70 must report the RAR record");
    };
    assert_eq!(entry.archive_name, "Field Notes.rar");
}

/// Scene 155 (#867) starts from the clean stream scene 94's Cancel leaves:
/// New Archive plans the Linked Notes folder as a ZIP with the default
/// settings, and the review lists both links with their targets and warns
/// about the absolute one. The observer's Cancel writes nothing, and scene
/// 70 opens its RAR in place of the stream.
#[test]
#[cfg(unix)]
fn created_links_scene_reviews_both_links_and_warns_about_the_absolute_one() {
    use arcforge_core::archive::stream::{StreamFormat, StreamWriteOptions};
    use arcforge_core::archive::{
        CancellationToken, CreateFormat, CreateOptions, InputLimits, StreamLimits, create_archive,
        plan_new_archive_inputs,
    };
    let folder = tempfile::tempdir().unwrap();
    let directory = folder.path();
    let agenda = directory.join("Agenda.txt");
    fs::write(&agenda, b"Synthetic meeting agenda.\n").unwrap();
    // The folder as the harness writes it.
    let input = directory.join("Linked Notes");
    fs::create_dir(&input).unwrap();
    fs::write(
        input.join("readme.txt"),
        b"Notes kept next to their links.\n",
    )
    .unwrap();
    std::os::unix::fs::symlink("readme.txt", input.join("latest")).unwrap();
    std::os::unix::fs::symlink("/etc/hosts", input.join("hosts")).unwrap();
    fs::write(
        directory.join("Field Notes.rar"),
        hex_bytes(include_str!(
            "../../../../tests/fixtures/rar-field-notes.hex"
        )),
    )
    .unwrap();
    let stream = directory.join("Agenda.txt.xz");
    let inputs = plan_new_archive_inputs(
        std::slice::from_ref(&agenda),
        &InputLimits::from(&StreamLimits::default()),
        &CancellationToken::new(),
    )
    .unwrap();
    let options = CreateOptions {
        format: CreateFormat::Stream(StreamWriteOptions {
            format: StreamFormat::Xz,
            level: 0,
        }),
        ..CreateOptions::default()
    };
    create_archive(
        &inputs,
        &stream,
        &options,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    let saved_copy = directory.join("workspace-demo-edited.zip");

    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    files_sidebar(&mut workspace, &context);
    let answer = Arc::new(Mutex::new(None));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (slot, recorder) = (answer.clone(), asked.clone());
    workspace.set_native_alerts(Box::new(move |alert, _| {
        recorder.lock().unwrap().push(alert.question.clone());
        Box::pin(Pending(slot.clone()))
    }));
    let mut frame = 0;
    let mut run = |workspace: &mut ArchiveWorkspace, scene: Scene, preparing: bool| {
        native_workspace_frame(
            &context,
            workspace,
            egui::vec2(1280.0, 800.0),
            frame,
            Vec::new(),
        );
        frame += 1;
        let prepared = if preparing {
            workspace
                .prepare_native_capture(scene, &context, &saved_copy)
                .unwrap_or_else(|error| panic!("{}: {error}", scene.name()))
        } else {
            None
        };
        if prepared.is_none()
            && workspace.capture_creation_destination(scene, preparing, &saved_copy, &context)
        {
            workspace.service_native_picker(&NoNativeParent, &context);
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
        prepared
    };
    workspace.open(stream.clone(), &context);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while workspace.document.is_none() || workspace.current.is_some() {
        run(&mut workspace, Scene::NewStreamCreated, false);
        assert!(
            std::time::Instant::now() < deadline,
            "the stream did not open"
        );
    }

    let ready = loop {
        if let Some(ready) = run(&mut workspace, Scene::CreatedLinksReview, true) {
            break ready;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "scene 155 did not become ready"
        );
    };
    let ReadyScene::NewArchive(review) = ready else {
        panic!("scene 155 must report the New Archive record");
    };
    assert_eq!(review.archive_name, "Agenda.txt.xz");
    assert!(!review.document_dirty && review.error.is_none());
    let alert = review.alert.expect("scene 155 shows an alert");
    assert_eq!(alert.question, platform_case("Review New ZIP Archive"));
    assert_eq!(alert.kind, "warning");
    assert_eq!(
        alert.actions,
        cased(&["Choose Destination…", "Add More Inputs…", "Options…"])
    );
    assert_eq!(
        review.options,
        cased(&[
            "Compression…",
            "Password…",
            "Volumes…",
            "One ZIP per Input…",
            "ZIP Write Limits…"
        ])
    );
    let rows = format!("{}\n{}", alert.detail, alert.details.unwrap_or_default());
    for text in [
        "Deflate level",
        "No password.",
        "\"Linked Notes/hosts\" is a link to the absolute path \"/etc/hosts\". It is stored as it is, as tar stores it, so the archive shows a path of this computer.",
        "Linked Notes/hosts · Link to /etc/hosts · absolute target",
        "Linked Notes/latest · Link to readme.txt",
        "Linked Notes/readme.txt",
    ] {
        assert!(rows.contains(text), "{text}: {rows}");
    }
    let latest = rows
        .lines()
        .find(|line| line.contains("Linked Notes/latest"))
        .unwrap();
    assert!(!latest.contains("absolute target"), "{latest}");
    // Only the review reached the screen.
    assert_eq!(*asked.lock().unwrap(), cased(&["Review New ZIP Archive"]));

    *answer.lock().unwrap() = Some(NativeAlertAnswer::Cancel);
    for _ in 0..8 {
        run(&mut workspace, Scene::CreatedLinksReview, false);
    }
    assert!(workspace.new_archive.is_none());
    assert!(!directory.join("Linked Notes.zip").exists());
    assert_eq!(
        fs::read_link(input.join("hosts")).unwrap(),
        Path::new("/etc/hosts")
    );

    let ready = loop {
        if let Some(ready) = run(&mut workspace, Scene::RarEntry, true) {
            break ready;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "scene 70 did not become ready"
        );
    };
    let ReadyScene::Rar(entry) = ready else {
        panic!("scene 70 must report the RAR record");
    };
    assert_eq!(entry.archive_name, "Field Notes.rar");
}

#[test]
fn rar_capture_scenes_reach_their_ready_state_with_the_real_fixtures() {
    let folder = PinnableDirectory::new("rar-capture");
    let directory = &folder.0;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let field_notes = hex_bytes(include_str!(
        "../../../../tests/fixtures/rar-field-notes.hex"
    ));
    fs::write(directory.join("Field Notes.rar"), &field_notes).unwrap();
    // Scene 80's self-extracting RAR is there from the start, as the
    // harness writes it, so scene 79 shows that Files does not list it.
    let sfx = directory.join("Field Notes SFX.exe");
    let sfx_bytes = [sfx_stub(), field_notes.clone()].concat();
    fs::write(&sfx, &sfx_bytes).unwrap();
    // Scene 105's: the same archive after a 3 MiB program.
    let setup = directory.join("Field Notes Setup.exe");
    let setup_bytes = [program_stub(3 << 20), field_notes].concat();
    fs::write(&setup, &setup_bytes).unwrap();
    // So is scene 87's TAR, which scene 79 lists.
    let tar = directory.join("Field Notes.tar.gz");
    write_tar_fixture(&tar);
    let tar_bytes = fs::read(&tar).unwrap();
    fs::copy(
        root.join("tests/fixtures/rars/rar50/header_encrypted.rar"),
        directory.join("locked.rar"),
    )
    .unwrap();
    // The existing file scene 76's Save As would replace.
    let review_target = directory.join("Field Notes copy.rar");
    fs::copy(
        root.join("tests/fixtures/rars/rar50/multifile.rar"),
        &review_target,
    )
    .unwrap();
    let input = directory.join("Station Log");
    fs::create_dir(&input).unwrap();
    fs::write(input.join("readings.csv"), b"time,depth\n09:00,4.2\n").unwrap();
    fs::write(input.join("notes.txt"), b"Calm sea.\n").unwrap();
    let saved_copy = directory.join("workspace-demo-edited.zip");

    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_desktop(Arc::new(Shown::default()));
    workspace.set_applications(Arc::new(Apps::default()));
    files_sidebar(&mut workspace, &context);
    let answer = Arc::new(Mutex::new(None));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (slot, recorder) = (answer.clone(), asked.clone());
    workspace.set_native_alerts(Box::new(move |alert, _| {
        recorder.lock().unwrap().push(alert.question.clone());
        Box::pin(Pending(slot.clone()))
    }));
    let cancel_password = Arc::new(AtomicBool::new(false));
    let prompted = Arc::new(Mutex::new(Vec::<PasswordRequest>::new()));
    let (canceled, prompts) = (cancel_password.clone(), prompted.clone());
    workspace.set_native_password_prompt(Box::new(move |request, _| {
        prompts.lock().unwrap().push(request);
        Box::pin(PromptUntilCanceled(canceled.clone()))
    }));

    let frame = std::cell::Cell::new(0);
    let ready = |workspace: &mut ArchiveWorkspace, scene: Scene| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            native_workspace_frame(
                &context,
                workspace,
                egui::vec2(1280.0, 800.0),
                frame.get(),
                Vec::new(),
            );
            frame.set(frame.get() + 1);
            // The session's order: after the frame, before the native shell.
            let prepared = workspace
                .prepare_native_capture(scene, &context, &saved_copy)
                .unwrap_or_else(|error| panic!("{}: {error}", scene.name()));
            if let Some(prepared) = prepared {
                return prepared;
            }
            workspace.capture_creation_destination(scene, true, &saved_copy, &context);
            workspace.service_native_picker(&NoNativeParent, &context);
            assert!(
                std::time::Instant::now() < deadline,
                "{} did not become ready",
                scene.name()
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    };

    // The frames after a scene was recorded and before the next one starts,
    // as the session runs them: the native picker and alerts are serviced
    // only when the capture lets them be.
    let between = |workspace: &mut ArchiveWorkspace, scene: Scene| {
        for _ in 0..8 {
            native_workspace_frame(
                &context,
                workspace,
                egui::vec2(1280.0, 800.0),
                frame.get(),
                Vec::new(),
            );
            frame.set(frame.get() + 1);
            if workspace.capture_creation_destination(scene, false, &saved_copy, &context) {
                workspace.service_native_picker(&NoNativeParent, &context);
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    };

    let ReadyScene::Rar(entry) = ready(&mut workspace, Scene::RarEntry) else {
        panic!("scene 70 must report the RAR record");
    };
    assert_eq!(entry.archive_name, "Field Notes.rar");
    assert_eq!(
        (entry.provider.as_str(), entry.format.as_str()),
        ("rars", "rar")
    );
    assert_eq!(entry.entries, 7);
    assert_eq!(
        entry.selected_entry.as_deref(),
        Some("Field Notes/Data/readings.csv")
    );
    assert_eq!(entry.entry_codec.as_deref(), Some("rar5"));
    assert_eq!(entry.entry_crc32.as_deref(), Some("e9e84636"));
    assert_eq!(entry.preview_bytes, Some(1629));
    assert_eq!(entry.selection_count, 1);
    assert_eq!((entry.inspector_tab, entry.inspector_visible), (0, true));
    assert_eq!(
        entry.entry_details,
        [
            "Method: Normal",
            "Dictionary: 1 MiB",
            "Solid: No",
            "Host OS: Unix"
        ]
    );
    assert!(!entry.dirty && entry.error.is_none());

    let ReadyScene::Rar(info) = ready(&mut workspace, Scene::RarInfo) else {
        panic!("scene 71 must report the RAR record");
    };
    assert_eq!(info.snapshot_id, entry.snapshot_id);
    assert_eq!(info.selected_entry, None);
    assert_eq!(info.selection_count, 0);
    assert!(info.entry_details.is_empty());
    assert_eq!((info.inspector_tab, info.inspector_visible), (1, true));
    assert_eq!(
        info.format_details,
        [
            "Version: RAR 5",
            "Solid: Yes",
            "Recovery record: Yes",
            "Content encryption: No",
            "Header encryption: No",
            "Dictionary: 1 MiB"
        ]
    );
    assert_eq!(info.implementation.as_deref(), Some("Native Rust, bundled"));
    // Save edits this archive, so Info lists no operation as unavailable.
    assert!(info.reasons.is_empty(), "{:?}", info.reasons);

    let ReadyScene::NewArchive(solid) = ready(&mut workspace, Scene::NewRarSolid) else {
        panic!("scene 72 must report the New Archive record");
    };
    let alert = solid.alert.expect("scene 72 shows an alert");
    assert_eq!(alert.question, platform_case("Solid Compression"));
    assert_eq!(alert.actions, cased(&["Not Solid", "Solid"]));
    assert_eq!(alert.kind, "warning");
    assert!(
        alert.detail.contains(SOLID_RAR4_WARNING),
        "{}",
        alert.detail
    );
    assert_eq!(solid.archive_name, "Field Notes.rar");
    // Only the solid question reached the screen: the capture answered the
    // review and the format and level steps before they were presented.
    assert_eq!(*asked.lock().unwrap(), cased(&["Solid Compression"]));
    assert!(solid.options.is_empty());
    *answer.lock().unwrap() = Some(NativeAlertAnswer::Action(1));
    // The review Solid leads to waits for scene 93 instead of being
    // presented in between.
    between(&mut workspace, Scene::NewRarSolid);
    assert_eq!(*asked.lock().unwrap(), cased(&["Solid Compression"]));

    // Scene 93: the review's Options… open its settings before the review
    // is presented, three actions besides Cancel (#502).
    let ReadyScene::NewArchive(options) = ready(&mut workspace, Scene::NewRarOptions) else {
        panic!("scene 93 must report the New Archive record");
    };
    let alert = options.alert.expect("scene 93 shows an alert");
    assert_eq!(alert.question, platform_case("RAR Options"));
    assert_eq!(
        alert.actions,
        cased(&["Compression…", "Password…", "More Options…"])
    );
    assert_eq!(alert.kind, "question");
    assert!(
        alert
            .detail
            .contains("RAR 4 · Normal · Solid · RAR archive\nNo password."),
        "{}",
        alert.detail
    );
    assert_eq!(
        *asked.lock().unwrap(),
        cased(&["Solid Compression", "RAR Options"])
    );
    // Cancel returns to the review, which scene 73 shows.
    *answer.lock().unwrap() = Some(NativeAlertAnswer::Cancel);
    between(&mut workspace, Scene::NewRarOptions);

    let ReadyScene::NewArchive(review) = ready(&mut workspace, Scene::NewRarReview) else {
        panic!("scene 73 must report the New Archive record");
    };
    let alert = review.alert.expect("scene 73 shows an alert");
    assert_eq!(alert.question, platform_case("Review New RAR Archive"));
    assert_eq!(
        alert.actions,
        cased(&["Choose Destination…", "Add More Inputs…", "Options…"])
    );
    // Every RAR setting stays behind Options….
    assert_eq!(
        review.options,
        cased(&["Compression…", "Password…", "Volumes…", "Recovery…"])
    );
    assert_eq!(alert.kind, "warning");
    for text in [
        "RAR 4 · Normal · Solid · RAR archive\nNo password.",
        SOLID_RAR4_WARNING,
        RAR_CREATE_POLICY.summary,
        "3 entries",
        "Station Log/readings.csv",
    ] {
        assert!(alert.detail.contains(text), "{text}: {}", alert.detail);
    }
    *answer.lock().unwrap() = Some(NativeAlertAnswer::Cancel);

    // Scene 74: the failed open asks for the password instead of
    // reporting a failure.
    let ReadyScene::UnlockPrompt(prompt) = ready(&mut workspace, Scene::EncryptedOpenPassword)
    else {
        panic!("scene 74 must report the password prompt");
    };
    let heading = "Enter the password for “locked.rar”.";
    assert_eq!(prompt.file_name, "locked.rar");
    assert_eq!(prompt.heading, heading);
    assert_eq!(
        prompt.detail,
        "Its list of files is encrypted. ArcForge keeps the password only while the archive is open."
    );
    assert!(!prompt.retry);
    assert_eq!(prompt.field, "Password");
    assert_eq!(prompt.confirm, None);
    assert_eq!(prompt.buttons, ["OK", "Cancel"]);
    assert_eq!(prompt.status, heading);
    assert!(prompt.error.is_none());
    assert!(workspace.document.is_none() && workspace.open_failure.is_none());
    assert!(!directory.join("Station Log.rar").exists());
    assert_eq!(
        *asked.lock().unwrap(),
        cased(&["Solid Compression", "RAR Options", "Review New RAR Archive"])
    );
    cancel_password.store(true, Ordering::Release);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(workspace.password_prompt.is_none());
    assert!(workspace.document.is_none());
    assert_eq!(
        workspace.status,
        "“locked.rar” was not opened without its password."
    );

    // Scene 81: a wrong password, refused by the archive's check value,
    // brings the prompt back with the reason.
    let ReadyScene::UnlockPrompt(retry) = ready(&mut workspace, Scene::WrongPasswordRetry) else {
        panic!("scene 81 must report the password prompt");
    };
    assert_eq!(retry.file_name, "locked.rar");
    assert_eq!(retry.heading, heading);
    assert_eq!(retry.detail, "The password is not correct. Try again.");
    assert!(retry.retry);
    assert_eq!(retry.field, "Password");
    assert_eq!(retry.confirm, None);
    assert_eq!(retry.buttons, ["OK", "Cancel"]);
    assert_eq!(retry.status, heading);
    assert!(retry.error.is_none());
    assert!(workspace.document.is_none() && workspace.open_failure.is_none());
    assert_eq!(prompted.lock().unwrap().len(), 2);
    assert!(!format!("{retry:?} {:?}", prompted.lock().unwrap()).contains(WRONG_PASSWORD));
    cancel_password.store(true, Ordering::Release);

    let source = directory.join("Field Notes.rar");
    let source_bytes = fs::read(&source).unwrap();
    let target_bytes = fs::read(&review_target).unwrap();
    // Each folder has one row, which carries its directory record.
    let staged_rows = [
        "Field Notes/",
        "Field Notes/About.txt",
        "Field Notes/Data/",
        "Field Notes/Data/readings.csv",
        "Field Notes/Journal/",
        "Field Notes/Journal/2026-11-29.txt",
    ];
    // Scene 75 starts once scene 81's Cancel has left the file closed.
    let ReadyScene::RarEdit(staged) = ready(&mut workspace, Scene::RarStagedEdit) else {
        panic!("scene 75 must report the RAR edit record");
    };
    assert!(workspace.capture_password_scene.is_none());
    assert_eq!(prompted.lock().unwrap().len(), 2);
    assert_eq!(staged.archive_name, "Field Notes.rar");
    assert_eq!(
        (staged.provider.as_str(), staged.format.as_str()),
        ("rars", "rar")
    );
    assert_eq!(staged.entries, 7);
    assert_eq!(staged.rows, staged_rows);
    assert_eq!(staged.marked_rows, ["Field Notes/About.txt · renamed"]);
    assert_eq!((staged.pending_deletions, staged.pending_renames), (1, 1));
    assert_eq!(
        staged.selected_entry.as_deref(),
        Some("Field Notes/About.txt")
    );
    assert_eq!(staged.preview_bytes, Some(368));
    assert_eq!((staged.inspector_tab, staged.inspector_visible), (0, true));
    assert!(staged.dirty && staged.error.is_none() && staged.alert.is_none());

    let ReadyScene::RarEdit(review) = ready(&mut workspace, Scene::RarSaveReview) else {
        panic!("scene 76 must report the RAR edit record");
    };
    let alert = review.alert.expect("scene 76 shows the save review");
    assert_eq!(alert.question, "Replace this file?");
    assert_eq!(alert.actions, ["Replace File"]);
    assert_eq!(alert.kind, "warning");
    assert!(
        alert.detail.contains("Field Notes copy.rar")
            && alert
                .detail
                .contains("This save replaces the existing file at this location."),
        "{}",
        alert.detail
    );
    assert_eq!(review.status, "Review the RAR metadata before saving.");
    assert_eq!(review.snapshot_id, staged.snapshot_id);
    assert_eq!(review.rows, staged_rows);
    assert_eq!((review.pending_deletions, review.pending_renames), (1, 1));
    assert_eq!(review.selected_entry, staged.selected_entry);
    assert_eq!(review.preview_bytes, Some(368));
    assert!(review.error.is_none());
    // The worker holds its verified stage beside the target while it waits.
    let stages = || {
        fs::read_dir(directory)
            .unwrap()
            .filter(|entry| {
                entry
                    .as_ref()
                    .unwrap()
                    .file_name()
                    .as_encoded_bytes()
                    .starts_with(b".arcforge-save-")
            })
            .count()
    };
    assert_eq!(stages(), 1);
    assert_eq!(fs::read(&review_target).unwrap(), target_bytes);
    *answer.lock().unwrap() = Some(NativeAlertAnswer::Cancel);

    let ReadyScene::RarEdit(canceled) = ready(&mut workspace, Scene::RarSaveCanceled) else {
        panic!("scene 77 must report the RAR edit record");
    };
    assert!(canceled.alert.is_none());
    assert_eq!(
        canceled.status,
        "Save canceled. Your changes are still staged."
    );
    assert_eq!(canceled.snapshot_id, staged.snapshot_id);
    assert_eq!(canceled.rows, staged_rows);
    assert_eq!(
        (canceled.pending_deletions, canceled.pending_renames),
        (1, 1)
    );
    assert!(canceled.dirty && canceled.error.is_none());
    assert_eq!(fs::read(&source).unwrap(), source_bytes);
    assert_eq!(fs::read(&review_target).unwrap(), target_bytes);
    assert_eq!(stages(), 0);

    let saved = directory.join("Field Notes edited.rar");
    assert!(!saved.exists());
    let ReadyScene::RarEdit(copy) = ready(&mut workspace, Scene::RarSavedCopy) else {
        panic!("scene 78 must report the RAR edit record");
    };
    assert_eq!(copy.archive_name, "Field Notes edited.rar");
    assert_ne!(copy.snapshot_id, staged.snapshot_id);
    assert_eq!(copy.entries, 6);
    assert_eq!(copy.rows, staged_rows);
    assert!(copy.marked_rows.is_empty(), "{:?}", copy.marked_rows);
    assert_eq!((copy.pending_deletions, copy.pending_renames), (0, 0));
    assert_eq!(
        copy.selected_entry.as_deref(),
        Some("Field Notes/About.txt")
    );
    assert_eq!(copy.preview_bytes, Some(368));
    assert_eq!(
        copy.saved_status.as_deref(),
        Some("Saved Field Notes edited.rar · 1 renamed or moved · 1 removed")
    );
    assert_eq!(
        copy.comment.as_deref(),
        Some("Field Notes: a sample made by RAR for ArcForge's screenshots.\n")
    );
    assert!(!copy.dirty && copy.error.is_none());
    assert_eq!(fs::read(&source).unwrap(), source_bytes);
    assert_eq!(fs::read(&review_target).unwrap(), target_bytes);
    assert_eq!(stages(), 0);
    let reopened = open_archive(
        &saved,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let mut names: Vec<_> = reopened
        .entries
        .iter()
        .map(|entry| entry.name.display.as_str())
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "Field Notes",
            "Field Notes/About.txt",
            "Field Notes/Data",
            "Field Notes/Data/readings.csv",
            "Field Notes/Journal",
            "Field Notes/Journal/2026-11-29.txt",
        ]
    );
    // Only the review asked a question after scene 73; the encrypted RAR
    // asked for its password, and the new-file save asked nothing.
    assert_eq!(
        asked.lock().unwrap().last().map(String::as_str),
        Some("Replace this file?")
    );

    write_capture_folder_files(directory);
    let ReadyScene::FilesSidebar(files) = ready(&mut workspace, Scene::FilesSidebarArchives) else {
        panic!("scene 79 must report the Files record");
    };
    assert_eq!(
        Some(files.place_label.as_str()),
        directory.file_name().and_then(|name| name.to_str())
    );
    assert!(files.place_pinned && files.place_expanded && files.place_selected);
    assert_eq!(files.place_status, None);
    // Plain files, records, images and logs are not listed.
    let listed = [
        "Station Log/",
        "Agenda.txt.xz",
        "Damaged.zip",
        "Field Notes copy.rar",
        "Field Notes edited.rar",
        "Field Notes.rar",
        "Field Notes.tar.gz",
        "locked.rar",
        "workspace-demo.zip",
    ];
    assert_eq!(files.rows, listed);
    // Everything fits below the folder's row in this window.
    assert!(files.place_row_visible);
    assert_eq!(files.visible_rows, listed);
    assert_eq!(files.archive_count, Some(8));
    assert!(files.listing_complete);
    assert_eq!(
        files.archive_name.as_deref(),
        Some("Field Notes edited.rar")
    );
    assert_eq!(files.snapshot_id.as_ref(), Some(&copy.snapshot_id));
    assert!(!files.dirty);
    assert_eq!((files.files_error, files.error), (None, None));
    assert_eq!(fs::read(&source).unwrap(), source_bytes);
    assert_eq!(fs::read(&review_target).unwrap(), target_bytes);

    // Scene 105: the open of the long self-extractor, held while it looks
    // for the archive, with that search's report on the status line.
    let ReadyScene::OpenStatus(search) = ready(&mut workspace, Scene::ArchiveSearchStatus) else {
        panic!("scene 105 must report the running open");
    };
    assert_eq!(search.archive_name, "Field Notes Setup.exe");
    assert!(search.opening && search.error.is_none());
    let total = search.total.unwrap();
    assert_eq!(total, setup_bytes.len() as u64);
    assert!((1..total).contains(&search.read), "{search:?}");
    assert_eq!(
        search.status,
        format!(
            "Looking for the archive… {} ({}%)",
            crate::bytes_progress(search.read, total),
            search.read * 100 / total
        )
    );
    assert!(workspace.document.is_none());
    assert_eq!(fs::read(&setup).unwrap(), setup_bytes);

    // Scene 118: the open of a long `.tar.gz`, held after a report with
    // bytes decoded, which have no share on the status line.
    let long_tar = setup.with_file_name(LONG_TAR_FIXTURE);
    let long_tar_bytes = long_tar_gz();
    fs::write(&long_tar, &long_tar_bytes).unwrap();
    let ReadyScene::OpenStatus(reading) = ready(&mut workspace, Scene::DecodedOpenStatus) else {
        panic!("scene 118 must report the running open");
    };
    assert_eq!(reading.archive_name, LONG_TAR_FIXTURE);
    assert!(reading.opening && reading.error.is_none());
    let total = reading.total.unwrap();
    assert_eq!(total, long_tar_bytes.len() as u64);
    assert!((1..total).contains(&reading.read), "{reading:?}");
    assert_eq!(
        reading.status,
        format!(
            "Reading archive metadata… {} ({}%) · {} decoded",
            crate::bytes_progress(reading.read, total),
            reading.read * 100 / total,
            crate::bytes_progress(reading.decoded, 0)
        )
    );
    assert!(workspace.document.is_none());
    assert_eq!(fs::read(&long_tar).unwrap(), long_tar_bytes);

    let ReadyScene::Rar(sfx_info) = ready(&mut workspace, Scene::SfxArchiveInfo) else {
        panic!("scene 80 must report the RAR record");
    };
    assert_eq!(sfx_info.archive_name, "Field Notes SFX.exe");
    assert_ne!(sfx_info.snapshot_id, copy.snapshot_id);
    assert_eq!(
        (sfx_info.provider.as_str(), sfx_info.format.as_str()),
        ("rars", "rar")
    );
    assert_eq!(sfx_info.entries, 7);
    assert_eq!(sfx_info.selected_entry, None);
    assert_eq!(sfx_info.selection_count, 0);
    assert_eq!(sfx_info.preview_bytes, None);
    assert!(sfx_info.entry_details.is_empty());
    assert_eq!(
        (sfx_info.inspector_tab, sfx_info.inspector_visible),
        (1, true)
    );
    // The archive's own rows, with the two that say it follows a program
    // and starts where the program ends.
    assert_eq!(
        sfx_info.format_details,
        [
            "Version: RAR 5",
            "Self-extracting: Yes",
            "Archive starts at: byte 4,096",
            "Solid: Yes",
            "Recovery record: Yes",
            "Content encryption: No",
            "Header encryption: No",
            "Dictionary: 1 MiB"
        ]
    );
    assert_eq!(
        sfx_info.implementation.as_deref(),
        Some("Native Rust, bundled")
    );
    // Save keeps the program in front of the archive, so nothing is
    // unavailable.
    assert!(sfx_info.reasons.is_empty(), "{:?}", sfx_info.reasons);
    assert!(!sfx_info.dirty && sfx_info.error.is_none());
    assert_eq!(fs::read(&sfx).unwrap(), sfx_bytes);
    assert_eq!(fs::read(&source).unwrap(), source_bytes);
    assert_eq!(stages(), 0);
    // Opening it asked no question.
    assert_eq!(
        asked.lock().unwrap().last().map(String::as_str),
        Some("Replace this file?")
    );

    // Scene 85: the six volumes RAR 7 wrote, copied as the harness copies
    // them, open from the last one in place of scene 80's archive (#84).
    let volumes = directory.join("Volume sets");
    fs::create_dir(&volumes).unwrap();
    for part in 1..=6 {
        fs::copy(
            root.join(format!(
                "tests/fixtures/rars/rar50/solid_multivol.part{part:02}.rar"
            )),
            volumes.join(format!("Survey.part{part:02}.rar")),
        )
        .unwrap();
    }
    let ReadyScene::Rar(set_info) = ready(&mut workspace, Scene::VolumeSetInfo) else {
        panic!("scene 85 must report the RAR record");
    };
    assert_eq!(set_info.archive_name, "Survey.part06.rar");
    assert_ne!(set_info.snapshot_id, sfx_info.snapshot_id);
    assert_eq!(set_info.entries, 2);
    assert_eq!(
        (set_info.inspector_tab, set_info.inspector_visible),
        (1, true)
    );
    assert!(
        set_info
            .format_details
            .iter()
            .any(|row| row == "Opened from: volume 6 (Survey.part06.rar)"),
        "{:?}",
        set_info.format_details
    );
    assert!(!set_info.reasons.is_empty());
    assert!(!set_info.dirty && set_info.error.is_none());

    // Scene 87 opens the compressed TAR in one step in place of scene 85's
    // set and selects a file.
    let ReadyScene::Tar(tar_entry) = ready(&mut workspace, Scene::TarEntry) else {
        panic!("scene 87 must report the TAR record");
    };
    assert_eq!(tar_entry.archive_name, "Field Notes.tar.gz");
    assert_ne!(tar_entry.snapshot_id, set_info.snapshot_id);
    assert_eq!(
        (tar_entry.provider.as_str(), tar_entry.format.as_str()),
        ("tar-rs", "tar-pax")
    );
    assert_eq!(tar_entry.entries, 4);
    assert_eq!(
        tar_entry.selected_entry.as_deref(),
        Some("Field Notes/Data/readings.csv")
    );
    // A TAR records no checksum of the file.
    assert_eq!(tar_entry.entry_crc32, None);
    assert_eq!(tar_entry.preview_bytes, Some(31));
    assert_eq!(
        (tar_entry.inspector_tab, tar_entry.inspector_visible),
        (0, true)
    );
    assert_eq!(tar_entry.entry_codec.as_deref(), Some("deflate"));
    // The file's TAR rows. ArcForge gives a member after the first an
    // extended header only for what USTAR cannot hold, so this test's TAR
    // has no exact time for the file; the harness writes one itself.
    assert_eq!(
        tar_entry.entry_details,
        [
            "Member type: File",
            "Header: USTAR",
            "Name stored in: Header",
            "Mode: 0644",
            "Owner: 0",
            "Group: 0",
            "Header offset: 3072"
        ]
    );
    assert!(!tar_entry.dirty && tar_entry.error.is_none());

    let ReadyScene::Tar(tar_info) = ready(&mut workspace, Scene::TarInfo) else {
        panic!("scene 88 must report the TAR record");
    };
    assert_eq!(tar_info.snapshot_id, tar_entry.snapshot_id);
    assert_eq!(tar_info.selected_entry, None);
    assert_eq!(tar_info.selection_count, 0);
    assert!(tar_info.entry_details.is_empty());
    assert_eq!(
        (tar_info.inspector_tab, tar_info.inspector_visible),
        (1, true)
    );
    assert_eq!(
        tar_info.format_details,
        [
            "TAR format: PAX",
            "Compression: gzip stream",
            "Check: CRC-32 and size of each gzip member",
            "Decoded size: 10 KiB (10,240 bytes)",
            "End of archive: Two zero blocks"
        ]
    );
    assert_eq!(
        tar_info.implementation.as_deref(),
        Some("Native Rust, bundled")
    );
    // Save edits this archive, so Info lists no operation as unavailable.
    assert!(tar_info.reasons.is_empty(), "{:?}", tar_info.reasons);
    assert!(!tar_info.dirty && tar_info.error.is_none());
    assert_eq!(fs::read(&tar).unwrap(), tar_bytes);
    assert_eq!(stages(), 0);

    // Scene 100: Archive > macOS Metadata in Archives… in front of the same TAR
    // (#494). The system's default is active, stated and the default
    // button; the observer cancels, so the choice and the TAR stay.
    let asked_before = asked.lock().unwrap().len();
    let ReadyScene::MacMetadata {
        snapshot_id,
        alert: choice,
    } = ready(&mut workspace, Scene::MacMetadata)
    else {
        panic!("scene 100 must report the alert");
    };
    assert_eq!(snapshot_id, tar_info.snapshot_id);
    let default = arcforge_core::archive::AppleDoubleChoice::default();
    let name = crate::preferences::mac_metadata_name(default);
    assert_eq!(choice.question, platform_case("macOS Metadata in Archives"));
    assert_eq!(choice.default_button, name);
    assert_eq!(choice.actions[0], name);
    assert_eq!(
        choice.actions,
        if cfg!(target_os = "macos") {
            cased(&["Apply to Files", "Ask", "Keep as ._ Files", "Leave Out"])
        } else {
            cased(&["Leave Out", "Ask", "Keep as ._ Files"])
        }
    );
    assert!(
        choice.detail.contains(&format!("Active · {name} · ")),
        "{}",
        choice.detail
    );
    assert_eq!(choice.kind, "question");
    assert_eq!(
        asked.lock().unwrap()[asked_before..],
        [platform_case("macOS Metadata in Archives")]
    );
    *answer.lock().unwrap() = Some(NativeAlertAnswer::Cancel);
    between(&mut workspace, Scene::MacMetadata);
    assert!(workspace.mac_metadata_dialog.is_none());
    assert_eq!(
        workspace.apple_double_policy,
        AppleDoublePolicy::Always(default)
    );
    assert_eq!(fs::read(&tar).unwrap(), tar_bytes);

    // Scenes 89 and 90: New Archive for the Station Log folder walks to
    // RAR 5 in 100 MB volumes and Recovery…, from the TAR of scene 88.
    let asked_before = asked.lock().unwrap().len();
    let ReadyScene::NewArchive(record) = ready(&mut workspace, Scene::NewRarRecoveryRecord) else {
        panic!("scene 89 must report the New Archive record");
    };
    let alert = record.alert.expect("scene 89 shows an alert");
    assert_eq!(alert.question, platform_case("Recovery Record"));
    assert_eq!(
        alert.actions,
        cased(&["No Recovery Record", "3%", "Other Percentages…"])
    );
    assert!(
        alert.detail.contains(&crate::recovery::repair_menu_path()),
        "{}",
        alert.detail
    );
    assert_eq!(record.archive_name, "Field Notes.tar.gz");
    // The capture answered the review and the steps before it.
    assert_eq!(
        asked.lock().unwrap()[asked_before..],
        cased(&["Recovery Record"])
    );
    // The observer can answer before the next scene starts, as Linux's
    // does: the review it returns to waits for that scene's walk instead
    // of being presented as an alert in between.
    *answer.lock().unwrap() = Some(NativeAlertAnswer::Cancel);
    between(&mut workspace, Scene::NewRarRecoveryRecord);

    let ReadyScene::NewArchive(volumes_step) = ready(&mut workspace, Scene::NewRarRecoveryVolumes)
    else {
        panic!("scene 90 must report the New Archive record");
    };
    let alert = volumes_step.alert.expect("scene 90 shows an alert");
    assert_eq!(alert.question, platform_case("Recovery Volumes"));
    assert_eq!(
        alert.actions,
        cased(&[
            "No Recovery Volumes",
            "10% of the Volumes",
            "Other Percentages…"
        ])
    );
    assert_eq!(
        asked.lock().unwrap()[asked_before..],
        cased(&["Recovery Record", "Recovery Volumes"])
    );
    *answer.lock().unwrap() = Some(NativeAlertAnswer::Cancel);
    between(&mut workspace, Scene::NewRarRecoveryVolumes);

    // Scene 91: the set whose second volume is missing, as the harness
    // writes it beside scene 85's set, checked from the empty window.
    let sets = tempfile::tempdir().unwrap();
    super::open_failure::recovery_sets(sets.path());
    for name in [
        "rev5.part1.rar",
        "rev5.part3.rar",
        "rev5.part4.rar",
        "rev5.part1.rev",
        "rev5.part2.rev",
    ] {
        fs::copy(sets.path().join(name), volumes.join(name)).unwrap();
    }
    let mut damaged =
        include_bytes!("../../../../tests/fixtures/rars/rar15_40/rar300/with_recovery_rar300.rar")
            .to_vec();
    damaged[5_000] ^= 0x55;
    fs::write(volumes.join("Notes.rar"), &damaged).unwrap();
    let before: Vec<_> = fs::read_dir(&volumes)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    let ReadyScene::Recovery(check) = ready(&mut workspace, Scene::RebuildVolumesCheck) else {
        panic!("scene 91 must report the recovery record");
    };
    assert!(workspace.new_archive.is_none(), "New Archive ended");
    assert!(workspace.document.is_none(), "the window is empty");
    assert_eq!(check.file_name, "rev5.part1.rar");
    assert!(!check.archive_open);
    assert_eq!(
        check.question,
        "Rebuild the missing volume of “rev5.part1.rar”?"
    );
    assert!(
        check.detail.starts_with("Missing: “rev5.part2.rar”."),
        "{}",
        check.detail
    );
    let into = if cfg!(windows) {
        "Rebuild into folder…"
    } else {
        "Rebuild into Folder…"
    };
    assert_eq!(check.actions, ["Rebuild", into]);
    assert_eq!(
        (check.dismiss, check.default_button.as_str()),
        ("Cancel", "Rebuild")
    );
    assert!(check.written.is_empty());
    *answer.lock().unwrap() = Some(NativeAlertAnswer::Cancel);

    // Scene 92: the damaged RAR repaired into a copy beside it.
    let ReadyScene::Recovery(repaired) = ready(&mut workspace, Scene::RepairResult) else {
        panic!("scene 92 must report the recovery record");
    };
    assert!(
        !volumes.join("rev5.part2.rar").exists(),
        "Cancel wrote nothing"
    );
    assert_eq!(repaired.file_name, "Notes.rar");
    assert!(repaired.archive_open);
    assert_eq!(repaired.question, "Repaired “Notes.rar”.");
    assert!(
        repaired.detail.contains("The copy is “Notes repaired.rar”"),
        "{}",
        repaired.detail
    );
    let open = if cfg!(windows) {
        "Open repaired archive"
    } else {
        "Open Repaired Archive"
    };
    assert_eq!(
        repaired.actions,
        [open, crate::open_failure::reveal_label()]
    );
    assert_eq!(
        (repaired.dismiss, repaired.default_button.as_str()),
        ("OK", "OK")
    );
    assert_eq!(repaired.written, ["Notes repaired.rar"]);
    assert_eq!(fs::read(volumes.join("Notes.rar")).unwrap(), damaged);
    assert_eq!(
        fs::read(volumes.join("Notes repaired.rar")).unwrap(),
        include_bytes!("../../../../tests/fixtures/rars/rar15_40/rar300/with_recovery_rar300.rar")
    );
    let mut after: Vec<_> = fs::read_dir(&volumes)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    after.retain(|name| name != "Notes repaired.rar");
    assert_eq!(after.len(), before.len(), "{after:?}");
    *answer.lock().unwrap() = Some(NativeAlertAnswer::Cancel);
}

/// In a short window the pinned folder's rows do not fit below its own
/// row, so scene 79 scrolls Files until the RAR, XZ and ZIP rows are all
/// in view.
#[test]
fn files_sidebar_scene_scrolls_the_rar_and_xz_rows_into_view() {
    let folder = PinnableDirectory::new("files-sidebar");
    let directory = &folder.0;
    // Folders come first, so forty of them push the archives far below
    // the folder's row.
    for index in 1..=40 {
        fs::create_dir(directory.join(format!("Folder {index:02}"))).unwrap();
    }
    for name in [
        "Field Notes.rar",
        "Field Notes copy.rar",
        "Field Notes edited.rar",
        "locked.rar",
    ] {
        fs::write(directory.join(name), b"Rar!\x1a\x07\x01\x00").unwrap();
    }
    write_capture_folder_files(directory);
    let saved_copy = directory.join("workspace-demo-edited.zip");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    files_sidebar(&mut workspace, &context);

    let files = files_sidebar_ready(
        &context,
        &mut workspace,
        egui::vec2(1280.0, 600.0),
        &saved_copy,
    );
    assert_eq!(files.rows.len(), 47);
    assert_eq!(files.rows[0], "Folder 01/");
    assert_eq!(
        files.rows[40..],
        [
            "Agenda.txt.xz",
            "Damaged.zip",
            "Field Notes copy.rar",
            "Field Notes edited.rar",
            "Field Notes.rar",
            "locked.rar",
            "workspace-demo.zip",
        ]
    );
    for name in [
        "Agenda.txt.xz",
        "Damaged.zip",
        "Field Notes copy.rar",
        "Field Notes edited.rar",
        "Field Notes.rar",
        "locked.rar",
    ] {
        assert!(
            files.visible_rows.iter().any(|row| row == name),
            "{name} is not in view: {:?}",
            files.visible_rows
        );
    }
    // The folder's row and its first folders scrolled out of view.
    assert!(!files.place_row_visible);
    assert!(!files.visible_rows.iter().any(|row| row == "Folder 01/"));
    assert_eq!(files.archive_name, None);
    assert_eq!(files.archive_count, Some(7));
}
