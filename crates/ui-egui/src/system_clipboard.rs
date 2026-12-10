//! Copy, Cut and Paste where another process can keep the clipboard busy.
//!
//! One process at a time can have the Windows clipboard open, and clipboard
//! listeners (Microsoft Defender, the clipboard history, remote desktop)
//! open it after every copy. The window layer tries for some 25 ms and then
//! drops the operation without a word (#709). On Windows the shell installs
//! this plugin instead: it takes every clipboard write and every request for
//! a paste from egui, for archive items, text fields and selected text
//! alike, runs them in order on a thread of their own, waits for a busy
//! clipboard up to a limit, and reports what did not work.
//!
//! The other systems have no such lock, so they keep the window layer.

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use egui::ViewportId;

use super::ArchiveWorkspace;

/// How long a copy or paste waits for a busy clipboard.
const BUSY_LIMIT: Duration = Duration::from_secs(1);
/// The pause between two attempts.
const BUSY_PAUSE: Duration = Duration::from_millis(10);

/// Why the system clipboard could not be used.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ClipboardError {
    /// Another process has it open. Trying again can succeed.
    Busy,
    Failed(String),
}

impl std::fmt::Display for ClipboardError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Busy => formatter.write_str("another application is using the clipboard"),
            Self::Failed(reason) => formatter.write_str(reason),
        }
    }
}

/// The text of the system clipboard. Each call is one attempt.
pub trait SystemClipboard: Send + 'static {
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
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum ClipboardFailure {
    Write {
        text: String,
        cut: bool,
        error: ClipboardError,
    },
    Read {
        error: ClipboardError,
    },
}

enum Request {
    Write {
        text: String,
        cut: bool,
        context: egui::Context,
    },
    Read {
        viewport: ViewportId,
        context: egui::Context,
    },
}

enum Reply {
    Pasted { viewport: ViewportId, text: String },
    Failed(ClipboardFailure),
}

type Replies = Arc<Mutex<VecDeque<Reply>>>;

pub(super) struct ClipboardPlugin {
    requests: Option<Sender<Request>>,
    worker: Option<JoinHandle<()>>,
    replies: Replies,
    failures: Vec<ClipboardFailure>,
    /// This pass handles a Cut.
    cut: bool,
    /// Pastes asked for in this pass, read after what the pass copies.
    reads: Vec<ViewportId>,
}

impl ClipboardPlugin {
    pub(super) fn new(clipboard: impl SystemClipboard, limit: Duration) -> Self {
        let (requests, received) = channel();
        let replies = Replies::default();
        let answers = replies.clone();
        let worker = std::thread::Builder::new()
            .name("arcforge-clipboard".into())
            .spawn(move || serve(clipboard, &received, &answers, limit))
            .ok();
        Self {
            requests: Some(requests),
            worker,
            replies,
            failures: Vec::new(),
            cut: false,
            reads: Vec::new(),
        }
    }

    pub(super) fn take_failures(&mut self) -> Vec<ClipboardFailure> {
        std::mem::take(&mut self.failures)
    }

    fn send(&mut self, request: Request) {
        let Some(Err(refused)) = self.requests.as_ref().map(|sender| sender.send(request)) else {
            return;
        };
        // The worker thread could not be started.
        let error = ClipboardError::Failed("the clipboard could not be opened".into());
        self.failures.push(match refused.0 {
            Request::Write { text, cut, .. } => ClipboardFailure::Write { text, cut, error },
            Request::Read { .. } => ClipboardFailure::Read { error },
        });
    }

    fn read(&mut self, viewport: ViewportId, context: &egui::Context) {
        self.send(Request::Read {
            viewport,
            context: context.clone(),
        });
    }
}

impl egui::Plugin for ClipboardPlugin {
    fn debug_name(&self) -> &'static str {
        "ArcForge system clipboard"
    }

    fn input_hook(&mut self, context: &egui::Context, input: &mut egui::RawInput) {
        let viewport = input.viewport_id;
        let mut wrote = false;
        self.cut = false;
        for event in std::mem::take(&mut input.events) {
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
                Some(Shortcut::Cut) => egui::Event::Cut,
                Some(Shortcut::Copy) => egui::Event::Copy,
                Some(Shortcut::Paste) => {
                    // A Paste before the Copy of the same frame means the
                    // text from before it.
                    if wrote {
                        self.reads.push(viewport);
                    } else {
                        self.read(viewport, context);
                    }
                    continue;
                }
                None => event,
            };
            // Edit > Cut and the context menus arrive as these events too.
            self.cut |= matches!(event, egui::Event::Cut);
            wrote |= matches!(event, egui::Event::Cut | egui::Event::Copy);
            input.events.push(event);
        }
        let mut pasted = Vec::new();
        let mut replies = self.replies.lock().unwrap_or_else(PoisonError::into_inner);
        for reply in std::mem::take(&mut *replies) {
            match reply {
                Reply::Failed(failure) => self.failures.push(failure),
                Reply::Pasted { viewport: to, text } if to == viewport => {
                    pasted.push(egui::Event::Paste(text));
                }
                // Keep it for its own window, unless that has closed.
                Reply::Pasted { viewport: to, .. } if !input.viewports.contains_key(&to) => {}
                reply => replies.push_back(reply),
            }
        }
        // They answer requests from before this frame's events.
        input.events.splice(0..0, pasted);
    }

    fn output_hook(&mut self, context: &egui::Context, output: &mut egui::FullOutput) {
        let cut = self.cut;
        for command in std::mem::take(&mut output.platform_output.commands) {
            match command {
                egui::OutputCommand::CopyText(text) => self.send(Request::Write {
                    text,
                    cut,
                    context: context.clone(),
                }),
                command => output.platform_output.commands.push(command),
            }
        }
        for (viewport, output) in &mut output.viewport_output {
            output.commands.retain(|command| {
                let paste = matches!(command, egui::ViewportCommand::RequestPaste);
                if paste {
                    self.reads.push(*viewport);
                }
                !paste
            });
        }
        for viewport in std::mem::take(&mut self.reads) {
            self.read(viewport, context);
        }
    }

    /// Text copied just before the window closed still reaches the clipboard.
    fn on_exit(&mut self, _context: &egui::Context) {
        self.requests = None;
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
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

/// Run the requests in the order they were made.
fn serve(
    mut clipboard: impl SystemClipboard,
    requests: &Receiver<Request>,
    replies: &Replies,
    limit: Duration,
) {
    for request in requests {
        let (reply, viewport, context) = match request {
            Request::Write { text, cut, context } => {
                match until_free(limit, || clipboard.write_text(&text)) {
                    Ok(()) => continue,
                    Err(error) => (
                        Reply::Failed(ClipboardFailure::Write { text, cut, error }),
                        ViewportId::ROOT,
                        context,
                    ),
                }
            }
            Request::Read { viewport, context } => {
                match until_free(limit, || clipboard.read_text()) {
                    // Without text the paste is still delivered, so archive
                    // items copied earlier are not pasted later by surprise.
                    Ok(text) => {
                        let text = text.unwrap_or_default().replace("\r\n", "\n");
                        (Reply::Pasted { viewport, text }, viewport, context)
                    }
                    Err(error) => (
                        Reply::Failed(ClipboardFailure::Read { error }),
                        ViewportId::ROOT,
                        context,
                    ),
                }
            }
        };
        replies
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(reply);
        context.request_repaint_of(viewport);
    }
}

fn until_free<T>(
    limit: Duration,
    mut attempt: impl FnMut() -> Result<T, ClipboardError>,
) -> Result<T, ClipboardError> {
    let started = Instant::now();
    loop {
        match attempt() {
            Err(ClipboardError::Busy) if started.elapsed() < limit => {
                std::thread::sleep(BUSY_PAUSE);
            }
            result => return result,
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
            self.status = match failure {
                ClipboardFailure::Read { error } => {
                    format!("Paste did nothing: {error}. Try again.")
                }
                ClipboardFailure::Write { text, cut, error } => {
                    if self.forget_clipboard_items(&text) {
                        let verb = if cut { "Cut" } else { "Copy" };
                        format!("{verb} did nothing: {error}. Try again.")
                    } else if cut {
                        // A text field has removed the text already.
                        format!(
                            "The cut text is not on the clipboard: {error}. Undo brings it back."
                        )
                    } else {
                        format!("Copy did nothing: {error}. Try again.")
                    }
                }
            };
        }
    }
}
