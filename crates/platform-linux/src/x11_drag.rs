//! Drag files out of the ArcForge window to another X11 client with XDND.
//!
//! winit keeps the implicit pointer grab of the press that started the drag,
//! so this worker never grabs the pointer. It follows the pointer with
//! `QueryPointer` on a connection of its own, speaks XDND to the window
//! under it, and owns `XdndSelection` for the file list. The receiver sees an
//! ordinary XDND source. The cursor of the ArcForge window, which X shows
//! during the grab wherever the pointer is, gives the drop feedback; X11 has
//! no drag image of its own.
//!
//! Nothing is extracted before the drop. A receiver that asks for the list
//! while the button is held, as Thunar does before it accepts a drop, gets
//! the paths the files will have; the files are written there after the
//! release over a window that took them, before that window is told of the
//! drop. A drag that ends anywhere else writes nothing.

use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};

pub use crate::wayland_drag::PreparedFiles;
use crate::wayland_drag::{FileListDelivery, PrepareFiles};

/// The paths of a drag, named before anything is written.
pub struct PlannedFiles {
    pub paths: Vec<PathBuf>,
    /// Write the files at `paths`; called only after a drop.
    pub write: PrepareFiles,
}

type Plan = Box<dyn FnOnce() -> Result<PlannedFiles, String> + Send>;

/// The XDND version ArcForge speaks.
const VERSION: u32 = 5;
/// The oldest version whose messages carry what this source needs.
const OLDEST_VERSION: u32 = 3;
const POLL: Duration = Duration::from_millis(10);
/// How long a release waits for the answer to the last position.
const STATUS_WAIT: Duration = Duration::from_millis(500);
/// How long the receiver has to ask for the files after the drop.
const TRANSFER_LIMIT: Duration = Duration::from_secs(60);
/// How long a receiver that has the files has to say it finished.
const FINISH_WAIT: Duration = if cfg!(test) {
    Duration::from_millis(40)
} else {
    Duration::from_secs(10)
};
/// How deep the search for an XDND-aware window goes below the root.
const SEARCH_DEPTH: usize = 12;

/// What the cursor shows while the button is held.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Feedback {
    /// The pointer is over a window that takes the files.
    Copy,
    /// No window under the pointer takes them, or it has not said yet.
    Refused,
    /// The drag is over.
    Ended,
}

pub struct Request {
    /// The ArcForge window: never a drop target, so a drag cannot drop the
    /// files back into the archive they came from.
    pub window: u32,
    pub plan: Plan,
    pub canceled: Box<dyn Fn() -> bool + Send>,
    pub feedback: Box<dyn Fn(Feedback) + Send>,
    pub complete: Box<dyn FnOnce(Result<bool, String>) + Send>,
}

/// The worker keeps one X connection and source window for successive drags.
pub struct ArchiveDrag(Sender<Request>);

impl ArchiveDrag {
    pub fn spawn() -> std::io::Result<Self> {
        let (sender, jobs) = mpsc::channel::<Request>();
        std::thread::Builder::new()
            .name("arcforge-x11-drag".into())
            .spawn(move || match x11::Connection::open() {
                Ok(mut display) => {
                    for request in jobs {
                        let complete = request.complete;
                        let feedback = request.feedback;
                        let result = display.begin(request.window).and_then(|()| {
                            run(&mut display, request.plan, &*request.canceled, &*feedback)
                        });
                        display.end();
                        feedback(Feedback::Ended);
                        complete(result);
                    }
                }
                Err(error) => {
                    for request in jobs {
                        (request.complete)(Err(error.clone()));
                    }
                }
            })?;
        Ok(Self(sender))
    }

    pub fn start(&self, request: Request) -> bool {
        self.0.send(request).is_ok()
    }
}

/// An XDND-aware window, and where its messages go.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Target {
    window: u32,
    /// The window named by `XdndProxy`, or the target itself.
    proxy: u32,
    version: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Pointer {
    x: i16,
    y: i16,
    held: bool,
    target: Option<Target>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Message {
    Enter,
    Position { x: i16, y: i16 },
    Leave,
    Drop,
}

/// A receiver's request for the file list, answered once.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct DataRequest {
    requestor: u32,
    property: u32,
    time: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Incoming {
    Status {
        target: u32,
        accepted: bool,
    },
    /// `accepted` is defined from version 5 on.
    Finished {
        target: u32,
        accepted: bool,
    },
    Data(DataRequest),
    /// Another client took `XdndSelection`.
    Lost,
}

/// The X11 side of one drag, so the protocol can be tested without a server.
trait Display {
    fn pointer(&mut self) -> Result<Pointer, String>;
    fn send(&mut self, target: Target, message: Message) -> Result<(), String>;
    fn next(&mut self) -> Result<Option<Incoming>, String>;
    /// Give the receiver the list, or tell it there is none.
    fn answer(&mut self, request: DataRequest, list: Option<&[u8]>) -> Result<(), String>;
}

/// Follow the held button until it is released or the drag is canceled,
/// then hand over the files if the window under the pointer took them.
fn run(
    display: &mut dyn Display,
    plan: Plan,
    canceled: &dyn Fn() -> bool,
    feedback: &dyn Fn(Feedback),
) -> Result<bool, String> {
    Drag {
        plan: Some(plan),
        write: None,
        list: None,
        failed: None,
        handed: None,
        target: None,
        accepted: false,
        awaiting_status: false,
        sent_at: None,
        shown: None,
    }
    .follow(display, canceled, feedback)
}

struct Drag {
    plan: Option<Plan>,
    write: Option<PrepareFiles>,
    /// The planned paths as a `text/uri-list`.
    list: Option<Vec<u8>>,
    /// Why the paths could not be planned.
    failed: Option<String>,
    /// When the files were written and recorded.
    handed: Option<Instant>,
    target: Option<Target>,
    accepted: bool,
    awaiting_status: bool,
    /// The last position sent, so an unchanged pointer sends nothing.
    sent_at: Option<(i16, i16)>,
    shown: Option<Feedback>,
}

impl Drag {
    fn follow(
        &mut self,
        display: &mut dyn Display,
        canceled: &dyn Fn() -> bool,
        feedback: &dyn Fn(Feedback),
    ) -> Result<bool, String> {
        let mut released_at = None;
        loop {
            if canceled() {
                self.leave(display)?;
                return Ok(false);
            }
            while let Some(incoming) = display.next()? {
                match incoming {
                    Incoming::Status { target, accepted } if self.is_target(target) => {
                        self.awaiting_status = false;
                        self.accepted = accepted;
                    }
                    // The paths, not the files: the drop has not happened.
                    Incoming::Data(request) => {
                        let list = self.planned();
                        display.answer(request, list)?;
                    }
                    Incoming::Lost => {
                        self.leave(display)?;
                        return Ok(false);
                    }
                    Incoming::Status { .. } | Incoming::Finished { .. } => {}
                }
            }
            let pointer = display.pointer()?;
            if pointer.held {
                self.track(display, pointer)?;
            } else {
                let released = *released_at.get_or_insert_with(Instant::now);
                if self.awaiting_status && released.elapsed() < STATUS_WAIT {
                    std::thread::sleep(POLL);
                    continue;
                }
                return self.release(display, canceled, feedback);
            }
            self.show(
                feedback,
                if self.target.is_some() && self.accepted {
                    Feedback::Copy
                } else {
                    Feedback::Refused
                },
            );
            std::thread::sleep(POLL);
        }
    }

    fn release(
        &mut self,
        display: &mut dyn Display,
        canceled: &dyn Fn() -> bool,
        feedback: &dyn Fn(Feedback),
    ) -> Result<bool, String> {
        if let Some(error) = self.failed.take() {
            self.leave(display)?;
            return Err(error);
        }
        let Some(target) = self.target.filter(|_| self.accepted) else {
            self.leave(display)?;
            return Ok(false);
        };
        self.show(feedback, Feedback::Ended);
        // A receiver that has the planned list may read it as soon as it
        // learns of the drop, so the files must be there first.
        if self.list.is_some() {
            match self.write_files(canceled) {
                Ok(true) => {}
                written => {
                    self.leave(display)?;
                    return written;
                }
            }
        }
        display.send(target, Message::Drop)?;
        self.deliver(display, target, canceled)
    }

    fn is_target(&self, window: u32) -> bool {
        self.target.is_some_and(|target| target.window == window)
    }

    fn show(&mut self, feedback: &dyn Fn(Feedback), shown: Feedback) {
        if self.shown != Some(shown) {
            self.shown = Some(shown);
            feedback(shown);
        }
    }

    /// Tell the window under the pointer where it is, and the one it left.
    fn track(&mut self, display: &mut dyn Display, pointer: Pointer) -> Result<(), String> {
        if pointer.target != self.target {
            self.leave(display)?;
            self.target = pointer.target;
            if let Some(target) = self.target {
                display.send(target, Message::Enter)?;
            }
        }
        let Some(target) = self.target else {
            return Ok(());
        };
        // One position at a time: the receiver answers each with a status.
        if !self.awaiting_status && self.sent_at != Some((pointer.x, pointer.y)) {
            display.send(
                target,
                Message::Position {
                    x: pointer.x,
                    y: pointer.y,
                },
            )?;
            self.sent_at = Some((pointer.x, pointer.y));
            self.awaiting_status = true;
        }
        Ok(())
    }

    fn leave(&mut self, display: &mut dyn Display) -> Result<(), String> {
        if let Some(target) = self.target.take() {
            display.send(target, Message::Leave)?;
        }
        self.accepted = false;
        self.awaiting_status = false;
        self.sent_at = None;
        Ok(())
    }

    /// The planned paths as a list, planned on the first request.
    fn planned(&mut self) -> Option<&[u8]> {
        if self.list.is_none()
            && let Some(plan) = self.plan.take()
        {
            let planned = plan().and_then(|planned| {
                let mut list = String::new();
                for path in &planned.paths {
                    list.push_str(&crate::file_uri(path)?);
                    list.push_str("\r\n");
                }
                Ok((list.into_bytes(), planned.write))
            });
            match planned {
                Ok((list, write)) => {
                    self.list = Some(list);
                    self.write = Some(write);
                }
                Err(error) => self.failed = Some(error),
            }
        }
        self.list.as_deref()
    }

    /// Write the files once, and record them before a receiver reads them.
    /// `Ok(false)` when the drag was canceled.
    fn write_files(&mut self, canceled: &dyn Fn() -> bool) -> Result<bool, String> {
        if self.handed.is_some() {
            return Ok(true);
        }
        if self.planned().is_none() {
            return Err(self
                .failed
                .take()
                .unwrap_or_else(|| "The dragged files could not be prepared".into()));
        }
        if canceled() {
            return Ok(false);
        }
        let write = self.write.take().expect("a planned drag can be written");
        let Some(files) = write()? else {
            return Ok(false);
        };
        if canceled() {
            return Ok(false);
        }
        (files.hand_off)(FileListDelivery::Unsent)?;
        self.handed = Some(Instant::now());
        Ok(true)
    }

    /// After the drop: give the receiver the list of written files when it
    /// asks, and wait for it to say it is done.
    fn deliver(
        &mut self,
        display: &mut dyn Display,
        target: Target,
        canceled: &dyn Fn() -> bool,
    ) -> Result<bool, String> {
        let dropped = Instant::now();
        loop {
            while let Some(incoming) = display.next()? {
                match incoming {
                    Incoming::Data(request) => match self.write_files(canceled) {
                        Ok(true) => display.answer(request, self.list.as_deref())?,
                        other => {
                            display.answer(request, None)?;
                            return other;
                        }
                    },
                    Incoming::Finished {
                        target: from,
                        accepted,
                    } if from == target.window => {
                        let success = accepted || target.version < 5;
                        return Ok(success && self.handed.is_some());
                    }
                    Incoming::Lost => return Ok(self.handed.is_some()),
                    Incoming::Status { .. } | Incoming::Finished { .. } => {}
                }
            }
            match self.handed {
                // An XDND 3 or 4 receiver may never say it finished.
                Some(at) if at.elapsed() > FINISH_WAIT => return Ok(true),
                None if dropped.elapsed() > TRANSFER_LIMIT => {
                    return Err("The receiving application did not ask for the files".into());
                }
                None if canceled() => return Ok(false),
                _ => {}
            }
            std::thread::sleep(POLL);
        }
    }
}

mod x11 {
    use x11rb::connection::Connection as _;
    use x11rb::protocol::Event;
    use x11rb::protocol::xproto::{
        Atom, AtomEnum, ClientMessageEvent, ConnectionExt as _, CreateWindowAux, EventMask,
        KeyButMask, PropMode, SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, Window, WindowClass,
    };
    use x11rb::rust_connection::RustConnection;
    use x11rb::wrapper::ConnectionExt as _;
    use x11rb::{CURRENT_TIME, NONE};

    use super::{
        DataRequest, Display, Incoming, Message, OLDEST_VERSION, Pointer, SEARCH_DEPTH, Target,
        VERSION,
    };

    x11rb::atom_manager! {
        Atoms: AtomsCookie {
            XdndAware,
            XdndProxy,
            XdndEnter,
            XdndPosition,
            XdndStatus,
            XdndLeave,
            XdndDrop,
            XdndFinished,
            XdndSelection,
            XdndActionCopy,
            XdndActionPrivate,
            TARGETS,
            URI_LIST: b"text/uri-list",
            TIME_STAMP: b"_ARCFORGE_DRAG_TIME",
        }
    }

    fn failed(error: impl std::fmt::Display) -> String {
        format!("X11 drag: {error}")
    }

    pub(super) struct Connection {
        connection: RustConnection,
        root: Window,
        source: Window,
        atoms: Atoms,
        /// The ArcForge window of the current drag.
        ours: Window,
        /// The server time the selection was taken at.
        time: u32,
    }

    impl Connection {
        pub(super) fn open() -> Result<Self, String> {
            let (connection, screen) = x11rb::connect(None).map_err(failed)?;
            let root = connection.setup().roots[screen].root;
            let atoms = Atoms::new(&connection)
                .map_err(failed)?
                .reply()
                .map_err(failed)?;
            let source = connection.generate_id().map_err(failed)?;
            connection
                .create_window(
                    0,
                    source,
                    root,
                    -10,
                    -10,
                    1,
                    1,
                    0,
                    WindowClass::INPUT_ONLY,
                    0,
                    &CreateWindowAux::new()
                        .override_redirect(1)
                        .event_mask(EventMask::PROPERTY_CHANGE),
                )
                .map_err(failed)?
                .check()
                .map_err(failed)?;
            Ok(Self {
                connection,
                root,
                source,
                atoms,
                ours: NONE,
                time: CURRENT_TIME,
            })
        }

        /// Take `XdndSelection` for a drag from `window`.
        pub(super) fn begin(&mut self, window: Window) -> Result<(), String> {
            self.ours = window;
            self.time = self.server_time()?;
            self.connection
                .set_selection_owner(self.source, self.atoms.XdndSelection, self.time)
                .map_err(failed)?;
            let owner = self
                .connection
                .get_selection_owner(self.atoms.XdndSelection)
                .map_err(failed)?
                .reply()
                .map_err(failed)?
                .owner;
            if owner != self.source {
                return Err("X11 drag: another application holds the drag selection".into());
            }
            Ok(())
        }

        pub(super) fn end(&mut self) {
            let _ = self
                .connection
                .set_selection_owner(NONE, self.atoms.XdndSelection, self.time);
            let _ = self.connection.flush();
        }

        /// A timestamp from the server: the time of a change to a property
        /// of the source window.
        fn server_time(&self) -> Result<u32, String> {
            self.connection
                .change_property8(
                    PropMode::APPEND,
                    self.source,
                    self.atoms.TIME_STAMP,
                    AtomEnum::STRING,
                    &[],
                )
                .map_err(failed)?;
            self.connection.flush().map_err(failed)?;
            let started = std::time::Instant::now();
            while started.elapsed() < std::time::Duration::from_secs(2) {
                match self.connection.poll_for_event().map_err(failed)? {
                    Some(Event::PropertyNotify(event))
                        if event.window == self.source && event.atom == self.atoms.TIME_STAMP =>
                    {
                        return Ok(event.time);
                    }
                    Some(_) => {}
                    None => std::thread::sleep(std::time::Duration::from_millis(2)),
                }
            }
            Err("X11 drag: the server did not report the time".into())
        }

        fn property(&self, window: Window, property: Atom, kind: AtomEnum) -> Option<u32> {
            self.connection
                .get_property(false, window, property, kind, 0, 1)
                .ok()?
                .reply()
                .ok()?
                .value32()?
                .next()
        }

        /// The XDND window this one stands for, if it is one.
        fn target(&self, window: Window) -> Option<Target> {
            let version = self.property(window, self.atoms.XdndAware, AtomEnum::ATOM)?;
            if version < OLDEST_VERSION {
                return None;
            }
            // A proxy counts only if it names itself, as the protocol asks.
            let proxy = self
                .property(window, self.atoms.XdndProxy, AtomEnum::WINDOW)
                .filter(|proxy| {
                    self.property(*proxy, self.atoms.XdndProxy, AtomEnum::WINDOW) == Some(*proxy)
                })
                .unwrap_or(window);
            Some(Target {
                window,
                proxy,
                version: version.min(VERSION),
            })
        }

        fn data(&self, message: Message, target: Target) -> [u32; 5] {
            let source = self.source;
            match message {
                Message::Enter => [
                    source,
                    target.version << 24,
                    self.atoms.URI_LIST,
                    NONE,
                    NONE,
                ],
                Message::Position { x, y } => [
                    source,
                    0,
                    (u32::from(x as u16) << 16) | u32::from(y as u16),
                    self.time,
                    self.atoms.XdndActionCopy,
                ],
                Message::Leave => [source, 0, 0, 0, 0],
                Message::Drop => [source, 0, self.time, 0, 0],
            }
        }

        fn kind(&self, message: Message) -> Atom {
            match message {
                Message::Enter => self.atoms.XdndEnter,
                Message::Position { .. } => self.atoms.XdndPosition,
                Message::Leave => self.atoms.XdndLeave,
                Message::Drop => self.atoms.XdndDrop,
            }
        }

        fn notify(
            &self,
            request: &DataRequest,
            target: Atom,
            property: Atom,
        ) -> Result<(), String> {
            let event = SelectionNotifyEvent {
                response_type: SELECTION_NOTIFY_EVENT,
                sequence: 0,
                time: request.time,
                requestor: request.requestor,
                selection: self.atoms.XdndSelection,
                target,
                property,
            };
            self.connection
                .send_event(false, request.requestor, EventMask::NO_EVENT, event)
                .map_err(failed)?;
            self.connection.flush().map_err(failed)
        }
    }

    impl Display for Connection {
        fn pointer(&mut self) -> Result<Pointer, String> {
            let reply = self
                .connection
                .query_pointer(self.root)
                .map_err(failed)?
                .reply()
                .map_err(failed)?;
            let held = reply.mask.contains(KeyButMask::BUTTON1);
            let mut window = reply.child;
            let mut target = None;
            for _ in 0..SEARCH_DEPTH {
                if window == NONE || window == self.ours {
                    break;
                }
                if let Some(found) = self.target(window) {
                    target = Some(found);
                    break;
                }
                window = self
                    .connection
                    .query_pointer(window)
                    .map_err(failed)?
                    .reply()
                    .map_err(failed)?
                    .child;
            }
            Ok(Pointer {
                x: reply.root_x,
                y: reply.root_y,
                held,
                target,
            })
        }

        fn send(&mut self, target: Target, message: Message) -> Result<(), String> {
            let event = ClientMessageEvent::new(
                32,
                target.window,
                self.kind(message),
                self.data(message, target),
            );
            self.connection
                .send_event(false, target.proxy, EventMask::NO_EVENT, event)
                .map_err(failed)?;
            self.connection.flush().map_err(failed)
        }

        fn next(&mut self) -> Result<Option<Incoming>, String> {
            loop {
                let Some(event) = self.connection.poll_for_event().map_err(failed)? else {
                    return Ok(None);
                };
                match event {
                    Event::ClientMessage(message) if message.window == self.source => {
                        let data = message.data.as_data32();
                        if message.type_ == self.atoms.XdndStatus {
                            let action = data[4];
                            return Ok(Some(Incoming::Status {
                                target: data[0],
                                accepted: data[1] & 1 == 1
                                    && (action == self.atoms.XdndActionCopy
                                        || action == self.atoms.XdndActionPrivate),
                            }));
                        }
                        if message.type_ == self.atoms.XdndFinished {
                            return Ok(Some(Incoming::Finished {
                                target: data[0],
                                accepted: data[1] & 1 == 1,
                            }));
                        }
                    }
                    Event::SelectionRequest(request)
                        if request.selection == self.atoms.XdndSelection =>
                    {
                        // An obsolete client names no property.
                        let property = if request.property == NONE {
                            request.target
                        } else {
                            request.property
                        };
                        let asked = DataRequest {
                            requestor: request.requestor,
                            property,
                            time: request.time,
                        };
                        if request.target == self.atoms.URI_LIST {
                            return Ok(Some(Incoming::Data(asked)));
                        }
                        if request.target == self.atoms.TARGETS {
                            self.connection
                                .change_property32(
                                    PropMode::REPLACE,
                                    asked.requestor,
                                    property,
                                    AtomEnum::ATOM,
                                    &[self.atoms.TARGETS, self.atoms.URI_LIST],
                                )
                                .map_err(failed)?;
                            self.notify(&asked, request.target, property)?;
                        } else {
                            self.notify(&asked, request.target, NONE)?;
                        }
                    }
                    Event::SelectionClear(clear) if clear.selection == self.atoms.XdndSelection => {
                        return Ok(Some(Incoming::Lost));
                    }
                    _ => {}
                }
            }
        }

        fn answer(&mut self, request: DataRequest, list: Option<&[u8]>) -> Result<(), String> {
            let Some(list) = list else {
                return self.notify(&request, self.atoms.URI_LIST, NONE);
            };
            self.connection
                .change_property8(
                    PropMode::REPLACE,
                    request.requestor,
                    request.property,
                    self.atoms.URI_LIST,
                    list,
                )
                .map_err(failed)?;
            self.notify(&request, self.atoms.URI_LIST, request.property)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use super::*;

    const FILES: Target = Target {
        window: 7,
        proxy: 7,
        version: 5,
    };
    const EDITOR: Target = Target {
        window: 9,
        proxy: 10,
        version: 4,
    };
    const LIST: &[u8] = b"file:///private/copy/Guide%20caf%C3%A9.txt\r\n";

    /// What happened, in order: messages to windows, answers, and the
    /// planning, writing and recording of the files.
    type Log = Arc<Mutex<Vec<String>>>;

    /// One step of the scripted pointer, and what arrives before it.
    struct Step {
        incoming: Vec<Incoming>,
        pointer: Pointer,
    }

    #[derive(Default)]
    struct Fake {
        steps: VecDeque<Step>,
        pending: VecDeque<Incoming>,
        /// Every status request gets this answer from the window it went to.
        accepts: Vec<u32>,
        log: Log,
        answers: Vec<(DataRequest, Option<Vec<u8>>)>,
        /// What the receiver does after the drop.
        after_drop: Vec<Incoming>,
    }

    impl Fake {
        fn held(&mut self, x: i16, target: Option<Target>) -> &mut Self {
            self.steps.push_back(Step {
                incoming: Vec::new(),
                pointer: Pointer {
                    x,
                    y: 5,
                    held: true,
                    target,
                },
            });
            self
        }

        fn released(&mut self, target: Option<Target>) -> &mut Self {
            self.steps.push_back(Step {
                incoming: Vec::new(),
                pointer: Pointer {
                    x: 0,
                    y: 5,
                    held: false,
                    target,
                },
            });
            self
        }

        fn arriving(&mut self, incoming: Incoming) -> &mut Self {
            self.steps.back_mut().unwrap().incoming.push(incoming);
            self
        }

        fn events(&self) -> Vec<String> {
            self.log.lock().unwrap().clone()
        }
    }

    impl Display for Fake {
        fn pointer(&mut self) -> Result<Pointer, String> {
            // The last step stays where it is.
            let step = self.steps.front_mut().unwrap();
            self.pending.extend(step.incoming.drain(..));
            let pointer = step.pointer;
            if self.steps.len() > 1 {
                self.steps.pop_front();
            }
            Ok(pointer)
        }

        fn send(&mut self, target: Target, message: Message) -> Result<(), String> {
            let name = match message {
                Message::Enter => "enter".to_owned(),
                Message::Position { x, .. } => format!("position {x}"),
                Message::Leave => "leave".to_owned(),
                Message::Drop => "drop".to_owned(),
            };
            self.log
                .lock()
                .unwrap()
                .push(format!("{name} to {}", target.proxy));
            match message {
                Message::Position { .. } => self.pending.push_back(Incoming::Status {
                    target: target.window,
                    accepted: self.accepts.contains(&target.window),
                }),
                Message::Drop => self.pending.extend(self.after_drop.drain(..)),
                Message::Enter | Message::Leave => {}
            }
            Ok(())
        }

        fn next(&mut self) -> Result<Option<Incoming>, String> {
            Ok(self.pending.pop_front())
        }

        fn answer(&mut self, request: DataRequest, list: Option<&[u8]>) -> Result<(), String> {
            self.log.lock().unwrap().push(
                if list.is_some() {
                    "answer list"
                } else {
                    "answer none"
                }
                .to_owned(),
            );
            self.answers.push((request, list.map(<[u8]>::to_vec)));
            Ok(())
        }
    }

    const ASKED: DataRequest = DataRequest {
        requestor: 7,
        property: 70,
        time: 3,
    };

    /// How the planned drag behaves.
    #[derive(Clone, Copy, Default)]
    struct Files {
        plan_fails: bool,
        write_fails: bool,
        stopped: bool,
    }

    struct Outcome {
        result: Result<bool, String>,
        feedback: Vec<Feedback>,
    }

    fn drive(fake: &mut Fake, cancel_after: Option<usize>, files: Files) -> Outcome {
        let log = fake.log.clone();
        let checks = AtomicUsize::new(0);
        let feedback = Mutex::new(Vec::new());
        let result = run(
            fake,
            Box::new(move || {
                log.lock().unwrap().push("plan".into());
                if files.plan_fails {
                    return Err("this file type can run as a program".into());
                }
                Ok(PlannedFiles {
                    paths: vec![PathBuf::from("/private/copy/Guide café.txt")],
                    write: Box::new(move || {
                        log.lock().unwrap().push("write".into());
                        if files.stopped {
                            return Ok(None);
                        }
                        if files.write_fails {
                            return Err("No space left on device".into());
                        }
                        Ok(Some(PreparedFiles {
                            paths: vec![PathBuf::from("/private/copy/Guide café.txt")],
                            hand_off: Box::new(move |_| {
                                log.lock().unwrap().push("record".into());
                                Ok(())
                            }),
                        }))
                    }),
                })
            }),
            &|| cancel_after.is_some_and(|after| checks.fetch_add(1, Ordering::Relaxed) >= after),
            &|shown| feedback.lock().unwrap().push(shown),
        );
        Outcome {
            result,
            feedback: feedback.into_inner().unwrap(),
        }
    }

    fn at(events: &[String], event: &str) -> usize {
        events
            .iter()
            .position(|found| found == event)
            .unwrap_or_else(|| panic!("no {event} in {events:?}"))
    }

    #[test]
    fn a_file_manager_that_asks_while_the_button_is_held_gets_paths_and_then_the_files() {
        let mut fake = Fake {
            accepts: vec![FILES.window],
            after_drop: vec![
                Incoming::Data(ASKED),
                Incoming::Finished {
                    target: FILES.window,
                    accepted: true,
                },
            ],
            ..Fake::default()
        };
        // Thunar asks for the list on the first position and refuses the
        // drop until it has it.
        fake.held(1, None)
            .held(2, Some(FILES))
            .arriving(Incoming::Data(ASKED))
            .held(3, Some(FILES))
            .released(Some(FILES));
        let outcome = drive(&mut fake, None, Files::default());

        assert_eq!(outcome.result, Ok(true));
        let events = fake.events();
        // The paths go out while the button is held; the files are written
        // after the release and before the receiver learns of the drop.
        assert!(at(&events, "plan") < at(&events, "answer list"));
        assert!(at(&events, "answer list") < at(&events, "position 3 to 7"));
        assert!(at(&events, "position 3 to 7") < at(&events, "write"));
        assert!(at(&events, "write") < at(&events, "record"));
        assert!(at(&events, "record") < at(&events, "drop to 7"));
        assert_eq!(events.last().map(String::as_str), Some("answer list"));
        assert_eq!(
            fake.answers,
            [(ASKED, Some(LIST.to_vec())), (ASKED, Some(LIST.to_vec()))]
        );
        assert_eq!(
            outcome.feedback,
            [Feedback::Refused, Feedback::Copy, Feedback::Ended]
        );
    }

    #[test]
    fn an_application_that_asks_after_the_drop_gets_the_files_written_then() {
        let mut fake = Fake {
            accepts: vec![EDITOR.window],
            after_drop: vec![
                Incoming::Data(ASKED),
                Incoming::Finished {
                    target: EDITOR.window,
                    accepted: false,
                },
            ],
            ..Fake::default()
        };
        fake.held(1, Some(EDITOR)).released(Some(EDITOR));
        let outcome = drive(&mut fake, None, Files::default());

        // XDND 4 defines no flag in Finished.
        assert_eq!(outcome.result, Ok(true));
        assert_eq!(
            fake.events(),
            [
                "enter to 10",
                "position 1 to 10",
                "drop to 10",
                "plan",
                "write",
                "record",
                "answer list"
            ]
        );
    }

    #[test]
    fn a_release_over_a_window_that_refuses_or_over_none_writes_nothing() {
        for target in [Some(EDITOR), None] {
            let mut fake = Fake::default();
            fake.held(1, target)
                .arriving(Incoming::Data(ASKED))
                .released(target);
            let outcome = drive(&mut fake, None, Files::default());

            assert_eq!(outcome.result, Ok(false));
            let events = fake.events();
            assert!(!events.iter().any(|event| event == "write"), "{events:?}");
            assert_eq!(fake.answers, [(ASKED, Some(LIST.to_vec()))]);
            if target.is_some() {
                assert_eq!(events.last().map(String::as_str), Some("leave to 10"));
            }
        }
    }

    #[test]
    fn escape_while_the_button_is_held_leaves_the_target_and_writes_nothing() {
        let mut fake = Fake {
            accepts: vec![FILES.window],
            ..Fake::default()
        };
        fake.held(1, Some(FILES))
            .arriving(Incoming::Data(ASKED))
            .held(2, Some(FILES));
        let outcome = drive(&mut fake, Some(3), Files::default());

        assert_eq!(outcome.result, Ok(false));
        let events = fake.events();
        assert!(!events.iter().any(|event| event == "write"), "{events:?}");
        assert_eq!(events.last().map(String::as_str), Some("leave to 7"));
    }

    #[test]
    fn moving_to_another_window_leaves_the_first_and_its_answer_does_not_count() {
        let mut fake = Fake {
            accepts: vec![FILES.window],
            ..Fake::default()
        };
        fake.held(1, Some(FILES)).held(2, Some(EDITOR));
        // A late status from the file manager arrives after the move.
        fake.arriving(Incoming::Status {
            target: FILES.window,
            accepted: true,
        })
        .released(Some(EDITOR));
        let outcome = drive(&mut fake, None, Files::default());

        assert_eq!(outcome.result, Ok(false));
        assert_eq!(
            fake.events(),
            [
                "enter to 7",
                "position 1 to 7",
                "leave to 7",
                "enter to 10",
                "position 2 to 10",
                "leave to 10",
            ]
        );
    }

    #[test]
    fn a_receiver_that_never_says_it_finished_still_completes_the_drop() {
        let mut fake = Fake {
            accepts: vec![FILES.window],
            after_drop: vec![Incoming::Data(ASKED)],
            ..Fake::default()
        };
        fake.held(1, Some(FILES)).released(Some(FILES));
        let started = Instant::now();
        let outcome = drive(&mut fake, None, Files::default());
        assert_eq!(outcome.result, Ok(true));
        assert!(fake.events().iter().any(|event| event == "record"));
        assert!(started.elapsed() >= FINISH_WAIT);
    }

    #[test]
    fn a_selection_that_cannot_be_planned_says_why_at_the_release_and_drops_nothing() {
        let mut fake = Fake {
            accepts: vec![FILES.window],
            ..Fake::default()
        };
        fake.held(1, Some(FILES))
            .arriving(Incoming::Data(ASKED))
            .released(Some(FILES));
        let outcome = drive(
            &mut fake,
            None,
            Files {
                plan_fails: true,
                ..Files::default()
            },
        );

        assert_eq!(
            outcome.result,
            Err("this file type can run as a program".into())
        );
        assert_eq!(fake.answers, [(ASKED, None)]);
        let events = fake.events();
        assert!(
            !events.iter().any(|event| event == "drop to 7"),
            "{events:?}"
        );
        assert_eq!(events.last().map(String::as_str), Some("leave to 7"));
    }

    #[test]
    fn stop_during_the_x11_write_leaves_without_an_error_or_a_drop() {
        let mut fake = Fake {
            accepts: vec![FILES.window],
            ..Fake::default()
        };
        fake.held(1, Some(FILES))
            .arriving(Incoming::Data(ASKED))
            .released(Some(FILES));
        let outcome = drive(
            &mut fake,
            None,
            Files {
                stopped: true,
                ..Files::default()
            },
        );
        let events = fake.events();
        assert!(events.iter().any(|event| event == "write"));
        assert!(
            !events
                .iter()
                .any(|event| event == "record" || event == "drop to 7")
        );
        assert_eq!(events.last().map(String::as_str), Some("leave to 7"));
        assert_eq!(outcome.result, Ok(false));
    }

    #[test]
    fn files_that_cannot_be_written_after_the_release_are_not_dropped() {
        let mut fake = Fake {
            accepts: vec![FILES.window],
            ..Fake::default()
        };
        fake.held(1, Some(FILES))
            .arriving(Incoming::Data(ASKED))
            .released(Some(FILES));
        let outcome = drive(
            &mut fake,
            None,
            Files {
                write_fails: true,
                ..Files::default()
            },
        );

        assert_eq!(outcome.result, Err("No space left on device".into()));
        let events = fake.events();
        assert!(
            !events
                .iter()
                .any(|event| event == "record" || event == "drop to 7")
        );
        assert_eq!(events.last().map(String::as_str), Some("leave to 7"));
    }
}
