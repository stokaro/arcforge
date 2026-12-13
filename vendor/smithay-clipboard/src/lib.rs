//! Smithay Clipboard
//!
//! Provides access to the Wayland clipboard for gui applications. The user
//! should have surface around.

#![deny(clippy::all, clippy::if_not_else, clippy::enum_glob_use)]
use std::ffi::c_void;
use std::io::Result;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use sctk::reexports::calloop::channel::{self, Sender};
use sctk::reexports::client::Connection;
use sctk::reexports::client::backend::Backend;
use sctk::reexports::client::protocol::{wl_data_device::WlDataDevice, wl_surface::WlSurface};

pub mod drag;
mod mime;
mod state;
mod worker;

/// Access to a Wayland clipboard.
pub struct Clipboard {
    worker: Arc<Worker>,
}

/// The thread, and its data device, that every `Clipboard` of one display
/// shares. Mutter sends drags and selections only to the data device a
/// client created last, so a device for each window took them from the
/// others, and closing that window left the client without one.
struct Worker {
    display: usize,
    /// A load sends its request and takes the reply under the lock, so two
    /// callers do not take each other's replies.
    requests: Mutex<(Sender<worker::Command>, Receiver<Result<String>>)>,
    clipboard_thread: Option<std::thread::JoinHandle<()>>,
}

/// The live workers, by display.
static WORKERS: Mutex<Vec<Weak<Worker>>> = Mutex::new(Vec::new());

/// Keeps the clipboard worker and the outbound lease alive until the drag ends.
pub struct DragDevice {
    device: WlDataDevice,
    _active: Arc<()>,
    _worker: Arc<Worker>,
}

impl AsRef<WlDataDevice> for DragDevice {
    fn as_ref(&self) -> &WlDataDevice {
        &self.device
    }
}

/// Borrow the clipboard's data device for an outbound drag on this display.
///
/// The caller supplies the origin surface and the compositor's serial for
/// the initiating press. Only the clipboard worker owns or releases the
/// device. Creating a second device can displace the first one on Mutter.
pub fn drag_device(display: usize, surface: WlSurface, serial: u32) -> Result<DragDevice> {
    let worker = WORKERS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .filter_map(Weak::upgrade)
        .find(|worker| worker.display == display)
        .ok_or_else(|| std::io::Error::other("the display has no Wayland clipboard"))?;
    let (reply, result) = mpsc::channel();
    let active = Arc::new(());
    let requests = worker
        .requests
        .try_lock()
        .map_err(|_| std::io::Error::other("the Wayland clipboard is busy"))?;
    requests
        .0
        .send(worker::Command::DragDevice {
            surface,
            serial,
            active: Arc::downgrade(&active),
            reply,
        })
        .map_err(|_| std::io::Error::other("the Wayland clipboard is unavailable"))?;
    drop(requests);
    let device = result
        .recv_timeout(Duration::from_secs(1))
        .map_err(std::io::Error::other)?
        .ok_or_else(|| std::io::Error::other("no Wayland data device for the drag origin"))?;
    Ok(DragDevice { device, _active: active, _worker: worker })
}

impl Clipboard {
    /// Creates new clipboard which will be running on its own thread with its
    /// own event queue to handle clipboard requests. Clipboards of the same
    /// display share that thread.
    ///
    /// # Safety
    ///
    /// `display` must be a valid `*mut wl_display` pointer, and it must remain
    /// valid for as long as `Clipboard` object is alive.
    pub unsafe fn new(display: *mut c_void) -> Self {
        let mut workers = WORKERS.lock().unwrap_or_else(PoisonError::into_inner);
        workers.retain(|worker| worker.strong_count() != 0);
        if let Some(worker) = workers
            .iter()
            .filter_map(Weak::upgrade)
            .find(|worker| worker.display == display as usize)
        {
            return Self { worker };
        }

        let backend = unsafe { Backend::from_foreign_display(display.cast()) };
        let connection = Connection::from_backend(backend);

        // Create channel to send data to clipboard thread.
        let (request_sender, rx_chan) = channel::channel();
        // Create channel to get data from the clipboard thread.
        let (clipboard_reply_sender, request_receiver) = mpsc::channel();

        let name = String::from("smithay-clipboard");
        let clipboard_thread = worker::spawn(name, connection, rx_chan, clipboard_reply_sender);

        let worker = Arc::new(Worker {
            display: display as usize,
            requests: Mutex::new((request_sender, request_receiver)),
            clipboard_thread,
        });
        workers.push(Arc::downgrade(&worker));
        Self { worker }
    }

    /// Load clipboard data.
    ///
    /// Loads content from a clipboard on a last observed seat.
    pub fn load(&self) -> Result<String> {
        self.worker.load(worker::Command::Load)
    }

    /// Store to a clipboard.
    ///
    /// Stores to a clipboard on a last observed seat.
    pub fn store<T: Into<String>>(&self, text: T) {
        self.worker.send(worker::Command::Store(text.into()));
    }

    /// Load primary clipboard data.
    ///
    /// Loads content from a  primary clipboard on a last observed seat.
    pub fn load_primary(&self) -> Result<String> {
        self.worker.load(worker::Command::LoadPrimary)
    }

    /// Store to a primary clipboard.
    ///
    /// Stores to a primary clipboard on a last observed seat.
    pub fn store_primary<T: Into<String>>(&self, text: T) {
        self.worker.send(worker::Command::StorePrimary(text.into()));
    }
}

impl Worker {
    fn send(&self, request: worker::Command) {
        let requests = self.requests.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = requests.0.send(request);
    }

    fn load(&self, request: worker::Command) -> Result<String> {
        let requests = self.requests.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = requests.0.send(request);

        if let Ok(reply) = requests.1.recv() {
            reply
        } else {
            // The clipboard thread is dead, however we shouldn't crash downstream, so
            // propogating an error.
            Err(std::io::Error::other("clipboard is dead."))
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // Shutdown smithay-clipboard.
        self.send(worker::Command::Exit);
        if let Some(clipboard_thread) = self.clipboard_thread.take() {
            let _ = clipboard_thread.join();
        }
    }
}
