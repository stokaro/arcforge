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
/// For the tests in which the clipboard is free again after a few attempts.
const PATIENT: Duration = Duration::from_secs(20);
const SHORT: Duration = Duration::from_millis(20);

fn context_with(clipboard: &FakeClipboard, limit: Duration) -> egui::Context {
    let context = egui::Context::default();
    context.add_plugin(ClipboardPlugin::new(clipboard.clone(), limit));
    context
}

/// What the command key sends on this system.
fn command() -> egui::Modifiers {
    if cfg!(target_os = "macos") {
        egui::Modifiers::MAC_CMD | egui::Modifiers::COMMAND
    } else {
        egui::Modifiers::CTRL | egui::Modifiers::COMMAND
    }
}

fn shortcut(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: command(),
    }
}

fn typed(text: &str) -> egui::Event {
    egui::Event::Text(text.into())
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

/// Two text fields, one of them for a password.
struct Fields<'a> {
    context: &'a egui::Context,
    text: String,
    password: String,
}

impl<'a> Fields<'a> {
    fn new(context: &'a egui::Context, text: &str) -> Self {
        let mut fields = Self {
            context,
            text: text.into(),
            password: String::new(),
        };
        fields.focus("text");
        fields.send(vec![]);
        fields.send(vec![shortcut(egui::Key::A)]);
        fields
    }

    fn focus(&self, field: &'static str) {
        self.context
            .memory_mut(|memory| memory.request_focus(egui::Id::unique(field)));
    }

    fn send(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
        let input = egui::RawInput {
            events,
            ..Default::default()
        };
        let mut output = self.context.run_ui(input, |ui| {
            let text = egui::TextEdit::singleline(&mut self.text);
            ui.add(text.id(egui::Id::unique("text")));
            let password = egui::TextEdit::singleline(&mut self.password).password(true);
            ui.add(password.id(egui::Id::unique("password")));
        });
        output.textures_delta.clear();
        output
    }
}

/// A clipboard listener opens the clipboard right after the Copy and keeps
/// it longer than the window layer waits. The Paste has to arrive anyway.
#[test]
fn paste_waits_for_a_clipboard_that_is_open_in_another_process() {
    let fixture = Fixture::new(b"unused.txt");
    let clipboard = FakeClipboard::default();
    let context = context_with(&clipboard, PATIENT);
    let mut workspace = moving_workspace(&fixture, &context);
    let mut frames = Frames::new(&context, egui::vec2(1300.0, 780.0));
    select_notes(&mut workspace);
    clipboard.keep_busy(12);
    workspace.dispatch_command(WorkspaceCommand::Copy, &context);
    frames.send(&mut workspace, vec![]);
    select_archive_folder(&mut workspace);
    clipboard.keep_busy(12);
    workspace.dispatch_command(WorkspaceCommand::Paste, &context);
    let output = frames.send(&mut workspace, vec![]);
    let commands = &output.viewport_output[&egui::ViewportId::ROOT].commands;
    assert!(
        !commands.contains(&egui::ViewportCommand::RequestPaste),
        "the window layer must not read the clipboard as well"
    );
    frames.send(&mut workspace, vec![]);
    finish_job(&mut workspace);
    assert_eq!(copied(&workspace), ["Archive/notes.txt"]);
    assert_eq!(clipboard.log(), ["write notes.txt", "read"]);
}

#[test]
fn a_paste_that_cannot_read_the_clipboard_says_so_and_can_be_repeated() {
    let fixture = Fixture::new(b"unused.txt");
    let clipboard = FakeClipboard::default();
    let context = context_with(&clipboard, SHORT);
    let mut workspace = moving_workspace(&fixture, &context);
    let mut frames = Frames::new(&context, egui::vec2(1300.0, 780.0));
    select_notes(&mut workspace);
    frames.send(&mut workspace, vec![shortcut(egui::Key::C)]);
    select_archive_folder(&mut workspace);
    let reason = "Paste did nothing: another application is using the clipboard. Try again.";
    clipboard.keep_busy(FOREVER);
    frames.send(&mut workspace, vec![shortcut(egui::Key::V)]);
    assert_eq!(workspace.status, reason);
    workspace.status.clear();
    // From the menu the window asks for the paste after the frame.
    workspace.dispatch_command(WorkspaceCommand::Paste, &context);
    frames.send(&mut workspace, vec![]);
    frames.send(&mut workspace, vec![]);
    assert_eq!(workspace.status, reason);
    assert!(copied(&workspace).is_empty());
    clipboard.keep_busy(0);
    frames.send(&mut workspace, vec![shortcut(egui::Key::V)]);
    finish_job(&mut workspace);
    assert_eq!(copied(&workspace), ["Archive/notes.txt"]);
}

#[test]
fn a_copy_or_cut_that_cannot_reach_the_clipboard_says_so_and_is_forgotten() {
    for (key, verb) in [(egui::Key::C, "Copy"), (egui::Key::X, "Cut")] {
        let fixture = Fixture::new(b"unused.txt");
        let clipboard = FakeClipboard::with_text("Previous text");
        clipboard.keep_busy(FOREVER);
        let context = context_with(&clipboard, SHORT);
        let mut workspace = moving_workspace(&fixture, &context);
        let mut frames = Frames::new(&context, egui::vec2(1300.0, 780.0));
        select_notes(&mut workspace);
        frames.send(&mut workspace, vec![shortcut(key)]);
        frames.send(&mut workspace, vec![]);
        let reason =
            format!("{verb} did nothing: another application is using the clipboard. Try again.");
        assert_eq!(workspace.status, reason);
        assert!(!workspace.has_clipboard_items());
        assert_eq!(clipboard.text().as_deref(), Some("Previous text"));
    }
}

/// The clipboard still holds the text from before the copy that failed. A
/// paste pressed before the user could see that must not bring it back.
#[test]
fn a_paste_right_after_a_failed_copy_does_not_paste_the_old_text() {
    let fixture = Fixture::new(b"unused.txt");
    let clipboard = FakeClipboard::with_text("notes.txt");
    let context = context_with(&clipboard, SHORT);
    let mut workspace = moving_workspace(&fixture, &context);
    let mut frames = Frames::new(&context, egui::vec2(1300.0, 780.0));
    select_notes(&mut workspace);
    clipboard.keep_busy(FOREVER);
    frames.send(&mut workspace, vec![shortcut(egui::Key::C)]);
    clipboard.keep_busy(0);
    frames.send(&mut workspace, vec![shortcut(egui::Key::V)]);
    assert_eq!(
        workspace.status,
        "Copy did nothing: another application is using the clipboard. Try again. \
         Nothing was pasted."
    );
    assert!(!workspace.has_staged_edits());
    assert!(clipboard.log().is_empty());
}

/// Holding the keys down queues a paste per repeat while the window waits.
/// Waiting for each of them would stop it for as long as the clipboard is
/// busy and then some.
#[test]
fn repeated_pastes_in_one_frame_wait_once_and_give_one_message() {
    let fixture = Fixture::new(b"unused.txt");
    let clipboard = FakeClipboard::with_text("notes.txt");
    let context = context_with(&clipboard, Duration::ZERO);
    let mut workspace = moving_workspace(&fixture, &context);
    let mut frames = Frames::new(&context, egui::vec2(1300.0, 780.0));
    let repeated = || vec![shortcut(egui::Key::V); 5];
    clipboard.keep_busy(FOREVER);
    frames.send(&mut workspace, repeated());
    // Without time to wait, each operation is one attempt.
    assert_eq!(clipboard.0.lock().unwrap().busy, FOREVER - 1);
    assert_eq!(
        workspace.status,
        "Paste did nothing: another application is using the clipboard. Try again."
    );
    select_notes(&mut workspace);
    frames.send(&mut workspace, vec![shortcut(egui::Key::C)]);
    frames.send(&mut workspace, repeated());
    assert_eq!(
        workspace.status,
        "Copy did nothing: another application is using the clipboard. Try again. \
         Nothing was pasted."
    );
}

#[test]
fn typing_right_after_a_paste_stays_behind_the_pasted_text() {
    let clipboard = FakeClipboard::with_text("pasted ");
    clipboard.keep_busy(12);
    let context = context_with(&clipboard, PATIENT);
    let mut fields = Fields::new(&context, "");
    fields.send(vec![
        typed("before "),
        shortcut(egui::Key::V),
        typed("after"),
    ]);
    fields.send(vec![typed(" it")]);
    assert_eq!(fields.text, "before pasted after it");
}

/// All of it in one frame, as after a frame that took long to draw.
#[test]
fn a_paste_sees_the_last_copy_or_cut_before_it() {
    let clipboard = FakeClipboard::with_text("Previous text");
    clipboard.keep_busy(12);
    let context = context_with(&clipboard, PATIENT);
    let mut fields = Fields::new(&context, "guide");
    fields.send(vec![
        shortcut(egui::Key::X),
        shortcut(egui::Key::V),
        typed("-"),
        shortcut(egui::Key::V),
        typed("."),
    ]);
    fields.send(vec![typed("txt")]);
    assert_eq!(fields.text, "guide-guide.txt");
    fields.send(vec![shortcut(egui::Key::A)]);
    fields.send(vec![shortcut(egui::Key::C)]);
    assert_eq!(clipboard.text().as_deref(), Some("guide-guide.txt"));
    assert_eq!(
        clipboard.log(),
        ["write guide", "read", "read", "write guide-guide.txt"]
    );
}

/// The menus ask for a paste after the frame, so a new archive can be open
/// when the text arrives.
#[test]
fn a_paste_stays_out_of_an_archive_opened_after_it_was_asked_for() {
    let fixture = Fixture::new(b"unused.txt");
    let clipboard = FakeClipboard::default();
    let context = context_with(&clipboard, SHORT);
    let mut workspace = moving_workspace(&fixture, &context);
    let mut frames = Frames::new(&context, egui::vec2(1300.0, 780.0));
    select_notes(&mut workspace);
    frames.send(&mut workspace, vec![shortcut(egui::Key::C)]);
    workspace.dispatch_command(WorkspaceCommand::Paste, &context);
    frames.send(&mut workspace, vec![]);
    let other = opened_workspace(&fixture, &context);
    workspace.document = other.document;
    frames.send(&mut workspace, vec![]);
    assert!(!workspace.has_staged_edits());
    assert!(
        workspace
            .status
            .starts_with("This archive was opened after the items were cut or copied."),
        "{}",
        workspace.status
    );
}

/// Nothing of the copy is left for after the frame, so quitting in the next
/// one cannot lose it.
#[test]
fn text_copied_just_before_quitting_is_on_the_clipboard() {
    let clipboard = FakeClipboard::default();
    clipboard.keep_busy(12);
    let context = context_with(&clipboard, PATIENT);
    let mut fields = Fields::new(&context, "last words");
    let output = fields.send(vec![shortcut(egui::Key::C)]);
    assert!(output.platform_output.commands.is_empty());
    assert_eq!(clipboard.text().as_deref(), Some("last words"));
}

#[test]
fn a_pasted_password_stays_out_of_the_status_line() {
    let fixture = Fixture::new(b"unused.txt");
    let clipboard = FakeClipboard::with_text("correct horse");
    let context = context_with(&clipboard, SHORT);
    let mut workspace = moving_workspace(&fixture, &context);
    let mut fields = Fields::new(&context, "");
    fields.focus("password");
    fields.send(vec![]);
    clipboard.keep_busy(FOREVER);
    fields.send(vec![shortcut(egui::Key::V)]);
    workspace.report_clipboard_failures(&context);
    assert_eq!(
        workspace.status,
        "Paste did nothing: another application is using the clipboard. Try again."
    );
    clipboard.keep_busy(0);
    let output = fields.send(vec![shortcut(egui::Key::V)]);
    workspace.report_clipboard_failures(&context);
    assert_eq!(fields.password, "correct horse");
    assert!(!workspace.status.contains("correct horse"));
    // What screen readers are told about the field.
    assert!(!format!("{:?}", output.platform_output.events).contains("correct horse"));
}
