//! A drag out of the window takes the memory agreed for the archive
//! (#1065). A drag cannot wait for an answer: a file that needs more fails,
//! and the window asks once the drag has ended.

use arcforge_core::archive::memory::capture_memory;

use super::temporary_copies::{drag_first_row, script_alerts, workspace_for};
use super::*;

const PLENTY: Option<u64> = Some(64 << 30);
/// Less than the 514 MiB that the archive's decoder needs.
const SHORT: Option<u64> = Some(64 << 20);

/// What another app gets of the first row, or why the drag gave nothing.
type Dropped = Result<Vec<u8>, String>;

/// A TAR in one raw block of a Zstandard frame with a 512 MiB window and no
/// content size: its decoder needs the whole window, and the TAR records
/// the sizes of its files, so that apps are offered them.
fn wide_tar(names: &[&str]) -> Fixture {
    let members: Vec<_> = names.iter().map(|name| (*name, name.as_bytes())).collect();
    let tar = super::large_open::ustar(&members);
    let mut frame = vec![0x28, 0xb5, 0x2f, 0xfd, 0x00, 19 << 3];
    frame.extend_from_slice(&(1 | (tar.len() as u32) << 3).to_le_bytes()[..3]);
    frame.extend_from_slice(&tar);
    let mut fixture = Fixture::new(b"unused.txt");
    fixture.path = fixture.directory.join("wide.tar.zst");
    fs::write(&fixture.path, frame).unwrap();
    fixture
}

/// The archive, opened while memory was plenty. It is short now.
fn opened(fixture: &Fixture, context: &egui::Context) -> ArchiveWorkspace {
    capture_memory::set(PLENTY);
    let workspace = workspace_for(fixture, context);
    capture_memory::set(SHORT);
    workspace
}

/// Drag the first row to another app, which reads the file before the drag
/// ends. Without `taken` it then refuses the drop.
fn drag_to_app(workspace: &mut ArchiveWorkspace, context: &egui::Context, taken: bool) -> Dropped {
    drag_first_row(workspace, context);
    #[cfg(target_os = "macos")]
    let (request, work) = {
        let (requests, ended, work) = workspace.prepare_native_archive_drag(context).unwrap();
        ((requests, ended), work)
    };
    #[cfg(windows)]
    let (request, work) = workspace.prepare_windows_archive_drag(context).unwrap();
    #[cfg(target_os = "linux")]
    let (request, work) = workspace.prepare_linux_archive_drag(context).unwrap();
    workspace.native_archive_drag_started(work, context);
    #[cfg(target_os = "macos")]
    let (dropped, end) = {
        let (requests, ended) = request;
        let mut read = Vec::new();
        for request in &requests {
            let open = request.open.as_ref().expect("apps are offered the file");
            read.push(open().map(|path| fs::read(path).unwrap()));
        }
        (read.swap_remove(0), move || ended(taken))
    };
    #[cfg(windows)]
    let (dropped, end) = {
        let copies = (request.open)(false);
        let dropped = copies
            .as_ref()
            .map(|copies| fs::read(&copies.paths()[0]).unwrap())
            .map_err(Clone::clone);
        let complete = request.complete;
        let end = move || {
            complete(match copies {
                _ if !taken => Ok(crate::DropOutcome::Canceled),
                Ok(copies) => copies.hand_off().map(|()| crate::DropOutcome::Copied),
                Err(error) => Err(error),
            })
        };
        (dropped, end)
    };
    #[cfg(target_os = "linux")]
    let (dropped, end) = {
        let copies = (request.plan)()
            .and_then(|planned| (planned.write)())
            .map(|copies| copies.expect("nothing stopped the write"));
        let dropped = copies
            .as_ref()
            .map(|copies| fs::read(&copies.paths()[0]).unwrap())
            .map_err(Clone::clone);
        let complete = request.complete;
        let end = move || {
            complete(match copies {
                _ if !taken => Ok(false),
                Ok(copies) => copies.hand_off().map(|()| true),
                Err(error) => Err(error),
            })
        };
        (dropped, end)
    };
    // While the button is held nothing is asked or reported.
    workspace.update_archive_drag();
    assert!(!workspace.memory_prompt_on_screen());
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    end();
    workspace.update_archive_drag();
    dropped
}

#[test]
fn a_drag_takes_the_memory_agreed_for_the_archive() {
    let _memory = hold_capture_memory();
    let fixture = wide_tar(&["notes.txt"]);
    let context = egui::Context::default();
    let mut workspace = opened(&fixture, &context);
    let asked = script_alerts(&mut workspace, &[]);
    let document = workspace.document.clone().unwrap();
    document.agree_memory(Some(600 << 20));

    let dropped = drag_to_app(&mut workspace, &context, true);
    assert_eq!(dropped, Ok(b"notes.txt".to_vec()));
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(asked.lock().unwrap().is_empty());
}

#[test]
fn a_drag_that_needs_more_memory_asks_after_the_drop_and_can_be_repeated() {
    let _memory = hold_capture_memory();
    let fixture = wide_tar(&["notes.txt"]);
    let context = egui::Context::default();
    let mut workspace = opened(&fixture, &context);
    let asked = script_alerts(&mut workspace, &[NativeAlertAnswer::Action(0)]);
    let document = workspace.document.clone().unwrap();

    let error = drag_to_app(&mut workspace, &context, true).unwrap_err();
    assert!(error.contains("“notes.txt” was not copied"), "{error}");
    assert!(error.contains("514 MiB of memory"), "{error}");
    assert!(error.contains("Use Extract to allow it"), "{error}");
    // The question says it all, so the message does not stay beside it.
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    {
        let asked = asked.lock().unwrap();
        assert_eq!(asked.len(), 1);
        let alert = &asked[0];
        assert_eq!(alert.question, "Allow ArcForge to use 514 MiB of memory?");
        assert!(
            alert.detail.contains("“notes.txt” was not copied"),
            "{}",
            alert.detail
        );
        assert!(alert.detail.contains("drag again"), "{}", alert.detail);
        assert!(
            !alert.detail.contains("Nothing has been written"),
            "{}",
            alert.detail
        );
        assert_eq!(alert.actions[0].label, "Allow");
    }
    assert!(document.agreed_memory().is_some());
    assert!(
        workspace.status.contains("Drag again"),
        "{}",
        workspace.status
    );

    let dropped = drag_to_app(&mut workspace, &context, true);
    assert_eq!(dropped, Ok(b"notes.txt".to_vec()));
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(asked.lock().unwrap().len(), 1);
}

#[test]
fn a_drag_without_the_memory_it_needs_leaves_the_file_out_and_says_so() {
    let _memory = hold_capture_memory();
    let fixture = wide_tar(&["notes.txt"]);
    let context = egui::Context::default();
    let mut workspace = opened(&fixture, &context);
    let asked = script_alerts(&mut workspace, &[NativeAlertAnswer::Cancel]);
    let document = workspace.document.clone().unwrap();

    drag_to_app(&mut workspace, &context, true).unwrap_err();
    workspace.service_native_picker(&NoNativeParent, &context);
    assert_eq!(asked.lock().unwrap().len(), 1);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(document.agreed_memory().is_none());
    assert!(
        workspace
            .status
            .starts_with("“notes.txt” was not copied: decoding needs 514 MiB"),
        "{}",
        workspace.status
    );
}

#[test]
fn a_refused_drag_asks_for_no_memory() {
    let _memory = hold_capture_memory();
    let fixture = wide_tar(&["notes.txt"]);
    let context = egui::Context::default();
    let mut workspace = opened(&fixture, &context);
    let asked = script_alerts(&mut workspace, &[]);
    workspace.status = "Ready".into();

    drag_to_app(&mut workspace, &context, false).unwrap_err();
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(asked.lock().unwrap().is_empty());
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(workspace.status, "Ready");
}

/// Where the question cannot be asked, the message names the file and the
/// other way to allow the memory.
#[test]
fn a_drag_whose_question_cannot_be_asked_reports_the_file_and_the_way() {
    let _memory = hold_capture_memory();
    let fixture = wide_tar(&["notes.txt"]);
    let context = egui::Context::default();
    for unavailable in [true, false] {
        let mut workspace = opened(&fixture, &context);
        let asked = script_alerts(
            &mut workspace,
            &[NativeAlertAnswer::Unavailable("no display".into())],
        );
        if unavailable {
            drag_to_app(&mut workspace, &context, true).unwrap_err();
        } else {
            // Another document took the archive's place during the drag.
            drag_to_app(&mut workspace, &context, true).unwrap_err();
            let other = Fixture::new(b"other.txt");
            workspace.document = workspace_for(&other, &context).document.clone();
        }
        workspace.service_native_picker(&NoNativeParent, &context);
        assert_eq!(asked.lock().unwrap().len(), usize::from(unavailable));
        let error = workspace.error.clone().unwrap_or_default();
        assert!(error.contains("“notes.txt” was not copied"), "{error}");
        assert!(error.contains("Use Extract to allow it"), "{error}");
        assert_eq!(error.contains("no display"), unavailable, "{error}");
    }
}

/// Finder takes the files one by one, so each of them fails. One question
/// covers them all, and a file that failed for another reason is named.
#[cfg(target_os = "macos")]
#[test]
fn files_that_finder_takes_share_one_question_about_memory() {
    let _memory = hold_capture_memory();
    let fixture = wide_tar(&["a.txt", "b.txt", "c.txt"]);
    let context = egui::Context::default();
    let mut workspace = opened(&fixture, &context);
    let asked = script_alerts(&mut workspace, &[NativeAlertAnswer::Cancel]);
    workspace.select_all_visible(&context);
    drag_first_row(&mut workspace, &context);
    let (requests, ended, work) = workspace.prepare_native_archive_drag(&context).unwrap();
    assert_eq!(requests.len(), 3);
    workspace.native_archive_drag_started(work, &context);
    (requests[0].claimed)();
    ended(true);
    let target = |name: &str| fixture.directory.join(name);

    let missing = fixture.directory.join("gone").join("c.txt");
    let other = (requests[2].write)(&missing, false).err().unwrap();
    for request in &requests[..2] {
        let error = (request.write)(&target(&request.name), false)
            .err()
            .unwrap();
        let named = format!("“{}” was not copied", request.name);
        assert!(error.contains(&named), "{error}");
        workspace.update_archive_drag();
    }
    workspace.service_native_picker(&NoNativeParent, &context);
    assert_eq!(asked.lock().unwrap().len(), 1);
    assert_eq!(workspace.error.as_deref(), Some(other.as_str()));

    // The user has answered. A later file is not asked about again.
    workspace.error = None;
    (requests[1].write)(&target("b.txt"), false).err().unwrap();
    workspace.update_archive_drag();
    workspace.service_native_picker(&NoNativeParent, &context);
    assert_eq!(asked.lock().unwrap().len(), 1);
    let error = workspace.error.clone().unwrap_or_default();
    assert!(error.contains("“b.txt” was not copied"), "{error}");
    assert!(!target("a.txt").exists() && !target("b.txt").exists());
}

/// File Explorer reads a stream, private copies or staged files. Each of
/// them takes the agreed memory, and without it says the same as an app's
/// copy.
#[cfg(windows)]
#[test]
fn file_explorer_gets_the_files_under_the_same_rule() {
    use std::io::{Read, Seek};

    type Way = fn(crate::WindowsArchiveDragRequest) -> Dropped;
    let ways: [(&str, Way); 3] = [
        ("stream", |request| {
            let files = (request.describe)()?;
            let load = files[0].contents.as_ref().expect("the file has contents");
            let (mut file, _) = load()?;
            // The host seeks before each read.
            file.rewind().unwrap();
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes).unwrap();
            Ok(bytes)
        }),
        ("copies", |request| {
            (request.open)(true).map(|copies| fs::read(&copies.paths()[0]).unwrap())
        }),
        ("staged", |request| {
            (request.stage)().map(|drop| fs::read(&drop.paths[0]).unwrap())
        }),
    ];
    let _memory = hold_capture_memory();
    let fixture = wide_tar(&["notes.txt"]);
    let context = egui::Context::default();
    for (name, way) in ways {
        for agreed in [true, false] {
            let mut workspace = opened(&fixture, &context);
            if agreed {
                let document = workspace.document.clone().unwrap();
                document.agree_memory(Some(600 << 20));
            }
            drag_first_row(&mut workspace, &context);
            let (mut request, work) = workspace.prepare_windows_archive_drag(&context).unwrap();
            workspace.native_archive_drag_started(work, &context);
            assert!(request.explorer_copies, "{name}");
            let complete = std::mem::replace(&mut request.complete, Box::new(|_| {}));
            let dropped = way(request);
            if agreed {
                assert_eq!(dropped, Ok(b"notes.txt".to_vec()), "{name}");
                continue;
            }
            let error = dropped.unwrap_err();
            assert!(
                error.contains("“notes.txt” was not copied"),
                "{name}: {error}"
            );
            complete(Err(error));
            workspace.update_archive_drag();
            assert!(workspace.memory_prompt_on_screen(), "{name}");
            assert!(workspace.error.is_none(), "{name}: {:?}", workspace.error);
        }
    }
}
