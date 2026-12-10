//! Copy, Cut and Paste while another process keeps the clipboard (#709).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::drag_targets::Frames;
use super::*;
use crate::system_clipboard::ClipboardPlugin;
use crate::{ClipboardError, SystemClipboard};

#[derive(Default)]
struct Contents {
    text: Option<String>,
    /// How many of the next attempts find the clipboard open elsewhere.
    busy: usize,
    /// The operations that got through, in order.
    log: Vec<String>,
}

#[derive(Clone, Default)]
struct FakeClipboard(Arc<Mutex<Contents>>);

impl FakeClipboard {
    fn with_text(text: &str) -> Self {
        let clipboard = Self::default();
        clipboard.0.lock().unwrap().text = Some(text.to_owned());
        clipboard
    }

    fn keep_busy(&self, attempts: usize) {
        self.0.lock().unwrap().busy = attempts;
    }

    fn text(&self) -> Option<String> {
        self.0.lock().unwrap().text.clone()
    }

    fn log(&self) -> Vec<String> {
        self.0.lock().unwrap().log.clone()
    }

    fn open(&self) -> Result<std::sync::MutexGuard<'_, Contents>, ClipboardError> {
        let mut contents = self.0.lock().unwrap();
        if contents.busy > 0 {
            contents.busy -= 1;
            return Err(ClipboardError::Busy);
        }
        Ok(contents)
    }
}

impl SystemClipboard for FakeClipboard {
    fn read_text(&mut self) -> Result<Option<String>, ClipboardError> {
        let mut contents = self.open()?;
        contents.log.push("read".into());
        Ok(contents.text.clone())
    }

    fn write_text(&mut self, text: &str) -> Result<(), ClipboardError> {
        let mut contents = self.open()?;
        contents.log.push(format!("write {text}"));
        contents.text = Some(text.to_owned());
        Ok(())
    }
}

/// Far more attempts than any limit in these tests allows.
const FOREVER: usize = usize::MAX;

fn context_with(clipboard: &FakeClipboard, limit: Duration) -> egui::Context {
    let context = egui::Context::default();
    context.add_plugin(ClipboardPlugin::new(clipboard.clone(), limit));
    context
}

fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

/// Draw frames until `done`, as the repaint after a clipboard reply does.
fn frames_until(
    frames: &mut Frames<'_>,
    workspace: &mut ArchiveWorkspace,
    what: &str,
    mut done: impl FnMut(&ArchiveWorkspace) -> bool,
) {
    let started = std::time::Instant::now();
    while !done(workspace) {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "{what}: {}",
            workspace.status
        );
        std::thread::sleep(Duration::from_millis(5));
        frames.send(workspace, vec![]);
    }
}

fn select_notes(workspace: &mut ArchiveWorkspace) {
    workspace.selected_entries = BTreeSet::from([0]);
    workspace.selected = Some(0);
}

fn select_archive_folder(workspace: &mut ArchiveWorkspace) {
    workspace.selected_entries.clear();
    workspace.selected = None;
    workspace.selected_folders = BTreeSet::from(["Archive/".to_owned()]);
}

fn copied(workspace: &ArchiveWorkspace) -> Vec<String> {
    let edits = &workspace.document.as_ref().unwrap().edits;
    let copied = edits.files().copied.keys();
    copied.map(|path| path.to_string()).collect()
}

/// A clipboard listener opens the clipboard right after the Copy and keeps
/// it longer than the window layer waits. The Paste has to arrive anyway.
#[test]
fn paste_waits_for_a_clipboard_that_is_open_in_another_process() {
    let fixture = Fixture::new(b"unused.txt");
    let clipboard = FakeClipboard::default();
    let context = context_with(&clipboard, Duration::from_secs(20));
    let mut workspace = moving_workspace(&fixture, &context);
    let mut frames = Frames::new(&context, egui::vec2(1300.0, 780.0));
    select_notes(&mut workspace);
    clipboard.keep_busy(12);
    workspace.dispatch_command(WorkspaceCommand::Copy, &context);
    frames.send(&mut workspace, vec![]);
    select_archive_folder(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::Paste, &context);
    let output = frames.send(&mut workspace, vec![]);
    let commands = &output.viewport_output[&egui::ViewportId::ROOT].commands;
    assert!(
        !commands.contains(&egui::ViewportCommand::RequestPaste),
        "the window layer must not read the clipboard as well"
    );
    frames_until(&mut frames, &mut workspace, "the copy", |workspace| {
        !copied(workspace).is_empty()
    });
    finish_job(&mut workspace);
    assert_eq!(copied(&workspace), ["Archive/notes.txt"]);
    assert_eq!(clipboard.log(), ["write notes.txt", "read"]);
}

#[test]
fn a_paste_that_cannot_read_the_clipboard_says_so_and_can_be_repeated() {
    let fixture = Fixture::new(b"unused.txt");
    let clipboard = FakeClipboard::default();
    let context = context_with(&clipboard, Duration::from_millis(50));
    let mut workspace = moving_workspace(&fixture, &context);
    let mut frames = Frames::new(&context, egui::vec2(1300.0, 780.0));
    select_notes(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::Copy, &context);
    frames.send(&mut workspace, vec![]);
    let started = std::time::Instant::now();
    while clipboard.text().is_none() {
        assert!(started.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(5));
    }
    clipboard.keep_busy(FOREVER);
    select_archive_folder(&mut workspace);
    frames.send(&mut workspace, vec![key(egui::Key::V, command())]);
    frames_until(&mut frames, &mut workspace, "the reason", |workspace| {
        workspace.status
            == "Paste did nothing: another application is using the clipboard. Try again."
    });
    assert!(copied(&workspace).is_empty());
    clipboard.keep_busy(0);
    frames.send(&mut workspace, vec![key(egui::Key::V, command())]);
    frames_until(&mut frames, &mut workspace, "the copy", |workspace| {
        !copied(workspace).is_empty()
    });
}

#[test]
fn a_copy_or_cut_that_cannot_reach_the_clipboard_says_so_and_is_forgotten() {
    for (shortcut, verb) in [(egui::Key::C, "Copy"), (egui::Key::X, "Cut")] {
        let fixture = Fixture::new(b"unused.txt");
        let clipboard = FakeClipboard::with_text("Previous text");
        clipboard.keep_busy(FOREVER);
        let context = context_with(&clipboard, Duration::from_millis(50));
        let mut workspace = moving_workspace(&fixture, &context);
        let mut frames = Frames::new(&context, egui::vec2(1300.0, 780.0));
        select_notes(&mut workspace);
        frames.send(&mut workspace, vec![key(shortcut, command())]);
        assert!(workspace.has_clipboard_items());
        let reason =
            format!("{verb} did nothing: another application is using the clipboard. Try again.");
        frames_until(&mut frames, &mut workspace, "the reason", |workspace| {
            workspace.status == reason
        });
        assert!(!workspace.has_clipboard_items());
        assert_eq!(clipboard.text().as_deref(), Some("Previous text"));
    }
}

/// Text fields use the same clipboard, in the order of the key presses.
#[test]
fn text_fields_cut_and_paste_through_the_clipboard_in_order() {
    let clipboard = FakeClipboard::with_text("Previous text");
    clipboard.keep_busy(3);
    let context = context_with(&clipboard, Duration::from_secs(20));
    let field = egui::Id::unique("field");
    let mut text = "guide".to_owned();
    let frame = |text: &mut String, events: Vec<egui::Event>| {
        let output = context.run_ui(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ui| {
                ui.add(egui::TextEdit::singleline(text).id(field));
                ui.memory_mut(|memory| memory.request_focus(field));
            },
        );
        output.drop_without_applying_deltas();
    };
    frame(&mut text, vec![]);
    frame(&mut text, vec![key(egui::Key::A, command())]);
    frame(
        &mut text,
        vec![
            key(egui::Key::X, command()),
            key(egui::Key::V, command()),
            key(egui::Key::V, command()),
        ],
    );
    assert_eq!(text, "");
    let started = std::time::Instant::now();
    while text != "guideguide" {
        assert!(started.elapsed() < Duration::from_secs(20), "{text}");
        std::thread::sleep(Duration::from_millis(5));
        frame(&mut text, vec![]);
    }
    assert_eq!(clipboard.log(), ["write guide", "read", "read"]);
}

#[test]
fn text_copied_just_before_the_window_closes_reaches_the_clipboard() {
    let clipboard = FakeClipboard::default();
    clipboard.keep_busy(3);
    let context = context_with(&clipboard, Duration::from_secs(20));
    context
        .run_ui(egui::RawInput::default(), |ui| {
            ui.ctx().copy_text("last words".into());
        })
        .drop_without_applying_deltas();
    context.on_exit();
    assert_eq!(clipboard.text().as_deref(), Some("last words"));
}

/// What the command key sends on this system.
fn command() -> egui::Modifiers {
    if cfg!(target_os = "macos") {
        egui::Modifiers::MAC_CMD | egui::Modifiers::COMMAND
    } else {
        egui::Modifiers::CTRL | egui::Modifiers::COMMAND
    }
}
