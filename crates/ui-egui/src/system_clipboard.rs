//! Copy, Cut and Paste where another process can keep the clipboard busy.
//!
//! One process at a time can have the Windows clipboard open, and clipboard
//! listeners (Microsoft Defender, the clipboard history, remote desktop)
//! open it after every copy. The window layer tries for some 25 ms and then
//! drops the operation without a word (#709). On Windows the shell installs
//! this plugin instead: it takes every clipboard write and every request for
//! a paste from egui, for archive items, text fields and selected text
//! alike, waits for a busy clipboard up to a limit, and reports what did not
//! work.
//!
//! It waits on the UI thread, as the window layer does. A paste that came
//! back later would land behind the characters typed after it, or in a field
//! or an archive that has been opened since; holding back all input until
//! then would stop the window just the same.
//!
//! The other systems have no such lock, so they keep the window layer.

use std::time::{Duration, Instant};

use egui::{ViewportId, ViewportIdMap};

use super::ArchiveWorkspace;

/// How long the copies and pastes of one pass wait for a busy clipboard.
/// Defender needed 10 to 34 ms on the hosted runners.
const BUSY_LIMIT: Duration = Duration::from_millis(500);
/// The pause between two attempts.
const BUSY_PAUSE: Duration = Duration::from_millis(5);

/// Why the system clipboard could not be used. Never carries its text,
/// which can be a password.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ClipboardError {
    /// Another process has it open. Trying again can succeed.
    Busy,
    /// Completes the sentence "Copy did nothing: …".
    Failed(&'static str),
}

impl std::fmt::Display for ClipboardError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Busy => "another application is using the clipboard",
            Self::Failed(reason) => reason,
        })
    }
}

/// The text of the system clipboard. Each call is one attempt.
pub trait SystemClipboard: Send + Sync + 'static {
    /// `None` when the clipboard holds no text.
    fn read_text(&mut self) -> Result<Option<String>, ClipboardError>;
    fn write_text(&mut self, text: &str) -> Result<(), ClipboardError>;
}

/// Let `clipboard` serve every copy and paste in `context`. The window layer
/// must then pass the clipboard shortcuts on as ordinary keys.
pub fn install_clipboard(context: &egui::Context, clipboard: impl SystemClipboard) {
    context.add_plugin(ClipboardPlugin::new(clipboard, BUSY_LIMIT));
}

/// A clipboard operation that did nothing.
pub(super) enum ClipboardFailure {
    Copy {
        /// Only to find the archive items it names.
        text: String,
        cut: bool,
        error: ClipboardError,
    },
    Paste(ClipboardError),
    /// Asked for before the failure of the copy before it was shown.
    PasteAfterCopy,
}

pub(super) struct ClipboardPlugin {
    clipboard: Box<dyn SystemClipboard>,
    limit: Duration,
    /// When this pass stops waiting; set by its first copy or paste.
    deadline: Option<Instant>,
    failures: Vec<ClipboardFailure>,
    /// This pass handles a Cut.
    cut: bool,
    /// Input for the next pass of each window.
    next: ViewportIdMap<Vec<egui::Event>>,
}

impl ClipboardPlugin {
    pub(super) fn new(clipboard: impl SystemClipboard, limit: Duration) -> Self {
        Self {
            clipboard: Box::new(clipboard),
            limit,
            deadline: None,
            failures: Vec::new(),
            cut: false,
            next: ViewportIdMap::default(),
        }
    }

    pub(super) fn take_failures(&mut self) -> Vec<ClipboardFailure> {
        std::mem::take(&mut self.failures)
    }

    fn paste(&mut self) -> Option<egui::Event> {
        match self.failures.last() {
            Some(ClipboardFailure::Copy { .. }) => {
                // The clipboard still has what was there before that copy.
                self.failures.push(ClipboardFailure::PasteAfterCopy);
                return None;
            }
            // A held key asks again and again: one message covers them all.
            Some(_) => return None,
            None => {}
        }
        match self.until_free(|clipboard| clipboard.read_text()) {
            // Without text the paste still arrives, so that the workspace
            // can say that the items copied earlier are gone.
            Ok(text) => Some(egui::Event::Paste(
                text.unwrap_or_default().replace("\r\n", "\n"),
            )),
            Err(error) => {
                self.failures.push(ClipboardFailure::Paste(error));
                None
            }
        }
    }

    /// Repeat `attempt` while the clipboard is busy and this pass has time.
    fn until_free<T>(
        &mut self,
        mut attempt: impl FnMut(&mut dyn SystemClipboard) -> Result<T, ClipboardError>,
    ) -> Result<T, ClipboardError> {
        let limit = self.limit;
        let deadline = *self.deadline.get_or_insert_with(|| Instant::now() + limit);
        loop {
            match attempt(self.clipboard.as_mut()) {
                Err(ClipboardError::Busy) if Instant::now() < deadline => {
                    std::thread::sleep(BUSY_PAUSE);
                }
                result => return result,
            }
        }
    }
}

impl egui::Plugin for ClipboardPlugin {
    fn debug_name(&self) -> &'static str {
        "ArcForge system clipboard"
    }

    fn input_hook(&mut self, context: &egui::Context, input: &mut egui::RawInput) {
        self.next
            .retain(|viewport, _| input.viewports.contains_key(viewport));
        self.cut = false;
        self.deadline = None;
        let mut wrote = false;
        let waiting = self.next.remove(&input.viewport_id).unwrap_or_default();
        let events = std::mem::take(&mut input.events);
        let mut events = waiting.into_iter().chain(events);
        while let Some(event) = events.next() {
            let shortcut = match &event {
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => clipboard_shortcut(*key, *modifiers),
                _ => None,
            };
            let event = match shortcut {
                Some(Shortcut::Paste) if wrote => {
                    // This pass copies only when it ends, and the paste has
                    // to see that. What was typed after it stays behind it.
                    let rest = std::iter::once(event).chain(events).collect();
                    self.next.insert(input.viewport_id, rest);
                    context.request_repaint_of(input.viewport_id);
                    break;
                }
                Some(Shortcut::Paste) => match self.paste() {
                    Some(paste) => paste,
                    None => {
                        context.request_repaint_of(ViewportId::ROOT);
                        continue;
                    }
                },
                Some(Shortcut::Cut) => egui::Event::Cut,
                Some(Shortcut::Copy) => egui::Event::Copy,
                None => event,
            };
            // The Edit menu and the context menus send these events too.
            self.cut |= matches!(event, egui::Event::Cut);
            wrote |= matches!(event, egui::Event::Cut | egui::Event::Copy);
            input.events.push(event);
        }
    }

    fn output_hook(&mut self, context: &egui::Context, output: &mut egui::FullOutput) {
        for command in std::mem::take(&mut output.platform_output.commands) {
            let egui::OutputCommand::CopyText(text) = command else {
                output.platform_output.commands.push(command);
                continue;
            };
            if let Err(error) = self.until_free(|clipboard| clipboard.write_text(&text)) {
                let cut = self.cut;
                self.failures
                    .push(ClipboardFailure::Copy { text, cut, error });
                context.request_repaint_of(ViewportId::ROOT);
            }
        }
        for (viewport, output) in &mut output.viewport_output {
            let asked = output.commands.len();
            output
                .commands
                .retain(|command| !matches!(command, egui::ViewportCommand::RequestPaste));
            if output.commands.len() == asked {
                continue;
            }
            // Read it now: the window shows the same field and archive.
            if let Some(paste) = self.paste() {
                self.next.entry(*viewport).or_default().insert(0, paste);
                context.request_repaint_of(*viewport);
            } else {
                context.request_repaint_of(ViewportId::ROOT);
            }
        }
    }
}

enum Shortcut {
    Cut,
    Copy,
    Paste,
}

/// The shortcuts the window layer turns into clipboard events by itself
/// when it owns the clipboard, the Windows ones included.
fn clipboard_shortcut(key: egui::Key, modifiers: egui::Modifiers) -> Option<Shortcut> {
    use egui::Key;
    let command = modifiers.command_only();
    match key {
        Key::Cut => Some(Shortcut::Cut),
        Key::X if command => Some(Shortcut::Cut),
        Key::Delete if modifiers.shift => Some(Shortcut::Cut),
        Key::Copy => Some(Shortcut::Copy),
        Key::C if command => Some(Shortcut::Copy),
        Key::Insert if modifiers.ctrl => Some(Shortcut::Copy),
        Key::Paste => Some(Shortcut::Paste),
        Key::V if command => Some(Shortcut::Paste),
        Key::Insert if modifiers.shift => Some(Shortcut::Paste),
        _ => None,
    }
}

/// Take Cut, Copy and Paste key presses from the window layer, which on
/// Linux turns Ctrl+V into a paste only when the clipboard holds text: files
/// copied in a file manager may come with none (#55). Text fields still
/// get the window layer's text. Elsewhere Paste also asks the window layer
/// for the text, which in a Wayland session is the Wayland clipboard's, the
/// one Copy wrote; when `files` says the workspace reads the clipboard's
/// files itself and the window layer has no text, Paste still reaches the
/// archive, with no text, in the next pass. The window must be made without
/// the window layer's clipboard shortcuts.
pub fn install_paste_shortcuts(context: &egui::Context, files: bool) {
    context.add_plugin(PasteShortcuts {
        files,
        pending: false,
    });
}

struct PasteShortcuts {
    files: bool,
    /// Paste asked the window layer for the text in the last pass.
    pending: bool,
}

impl egui::Plugin for PasteShortcuts {
    fn debug_name(&self) -> &'static str {
        "ArcForge paste shortcuts"
    }

    fn input_hook(&mut self, context: &egui::Context, input: &mut egui::RawInput) {
        let text_field = context.text_edit_focused();
        let viewport = input.viewport_id;
        // The window layer adds no event when the clipboard holds no text,
        // as when a file manager copied files.
        if std::mem::take(&mut self.pending)
            && self.files
            && !input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::Paste(_) | egui::Event::PasteImage(_)))
        {
            input.events.push(egui::Event::Paste(String::new()));
        }
        let mut requested = false;
        input.events.retain_mut(|event| {
            let egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } = event
            else {
                return true;
            };
            // The window layer's own shortcuts on Linux.
            let command = modifiers.command_only();
            let shortcut = match key {
                egui::Key::Cut => Shortcut::Cut,
                egui::Key::X if command => Shortcut::Cut,
                egui::Key::Copy => Shortcut::Copy,
                egui::Key::C if command => Shortcut::Copy,
                egui::Key::Paste => Shortcut::Paste,
                egui::Key::V if command => Shortcut::Paste,
                _ => return true,
            };
            *event = match shortcut {
                Shortcut::Cut => egui::Event::Cut,
                Shortcut::Copy => egui::Event::Copy,
                Shortcut::Paste => {
                    context.send_viewport_cmd_to(viewport, egui::ViewportCommand::RequestPaste);
                    requested |= !text_field;
                    return false;
                }
            };
            true
        });
        if requested {
            self.pending = true;
            context.request_repaint();
        }
    }
}

impl ArchiveWorkspace {
    /// Say in the status line which copy or paste did nothing, and why.
    pub(super) fn report_clipboard_failures(&mut self, context: &egui::Context) {
        let failures = context
            .with_plugin(ClipboardPlugin::take_failures)
            .unwrap_or_default();
        for failure in failures {
            match failure {
                ClipboardFailure::Copy { text, cut, error } => {
                    let items = self.forget_clipboard_items(&text);
                    self.status = if cut && !items {
                        // The text field has removed the text already.
                        format!(
                            "The cut text is not on the clipboard: {error}. Undo brings it back."
                        )
                    } else {
                        let verb = if cut { "Cut" } else { "Copy" };
                        format!("{verb} did nothing: {error}. Try again.")
                    };
                }
                ClipboardFailure::Paste(error) => {
                    self.status = format!("Paste did nothing: {error}. Try again.");
                }
                ClipboardFailure::PasteAfterCopy => self.status.push_str(" Nothing was pasted."),
            }
        }
    }
}
