//! Send file URLs on the compositor connection that owns the initiating press.

use std::fs::File;
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};

use async_io::{Async, Timer};
use futures_lite::{future, io::AsyncWriteExt};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_data_device::WlDataDevice, wl_data_device_manager, wl_data_source, wl_registry, wl_surface,
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop};

const URI_LIST: &str = "text/uri-list";
const TRANSFER_LIMIT: Duration = Duration::from_secs(60);
const PIPE_LIMIT: Duration = Duration::from_secs(3);

pub struct Origin {
    pub surface: wl_surface::WlSurface,
    pub serial: u32,
}

pub struct PreparedFiles {
    pub paths: Vec<PathBuf>,
    /// Retain the copies before a receiver can read a path.
    pub hand_off: Box<dyn FnOnce() -> Result<(), String> + Send>,
}

pub struct Request {
    pub trace: bool,
    pub origin: Origin,
    pub prepare: Box<dyn FnOnce() -> Result<PreparedFiles, String> + Send>,
    pub canceled: Box<dyn Fn() -> bool + Send>,
    pub complete: Box<dyn FnOnce(Result<bool, String>) + Send>,
}

/// The worker reuses the event queue and registry for successive drags. Winit
/// reads the shared socket independently while this worker prepares a copy.
pub struct ArchiveDrag(Sender<Request>);

impl ArchiveDrag {
    pub fn spawn<Device: AsRef<WlDataDevice> + Send + 'static>(
        connection: Connection,
        drag_device: impl Fn(&wl_surface::WlSurface, u32) -> Result<Device, String> + Send + 'static,
    ) -> std::io::Result<Self> {
        let (sender, jobs) = mpsc::channel::<Request>();
        std::thread::Builder::new()
            .name("arcforge-wayland-drag".into())
            .spawn(move || {
                let ready = setup(&connection);
                match ready {
                    Ok((manager, mut queue)) => {
                        for request in jobs {
                            if (request.canceled)() {
                                (request.complete)(Ok(false));
                                continue;
                            }
                            match drag_device(&request.origin.surface, request.origin.serial) {
                                Ok(device) if device.as_ref().is_alive() => {
                                    deliver(device.as_ref(), &manager, &mut queue, request);
                                }
                                Ok(_) => (request.complete)(Err(
                                    "The Wayland clipboard device closed before the drag started."
                                        .into(),
                                )),
                                Err(error) => (request.complete)(Err(error)),
                            }
                        }
                    }
                    Err(error) => {
                        if let Ok(request) = jobs.recv() {
                            (request.complete)(Err(error));
                        }
                    }
                }
            })?;
        Ok(Self(sender))
    }

    pub fn start(&self, request: Request) -> bool {
        self.0.send(request).is_ok()
    }
}

fn setup(
    connection: &Connection,
) -> Result<
    (
        wl_data_device_manager::WlDataDeviceManager,
        EventQueue<Offer>,
    ),
    String,
> {
    let (globals, queue) =
        registry_queue_init::<Offer>(connection).map_err(|error| error.to_string())?;
    let manager = globals
        .bind(&queue.handle(), 3..=3, ())
        .map_err(|error| error.to_string())?;
    Ok((manager, queue))
}

fn deliver(
    device: &WlDataDevice,
    manager: &wl_data_device_manager::WlDataDeviceManager,
    queue: &mut EventQueue<Offer>,
    request: Request,
) {
    let Request {
        origin,
        prepare,
        canceled,
        complete,
        trace,
    } = request;
    if canceled() {
        complete(Ok(false));
        return;
    }
    let handle = queue.handle();
    let source = manager.create_data_source(&handle, ());
    source.offer(URI_LIST.into());
    source.set_actions(wl_data_device_manager::DndAction::Copy);
    device.start_drag(Some(&source), &origin.surface, None, origin.serial);
    let mut offer = Offer::new(source.clone());

    if trace {
        eprintln!("wayland archive drag: offer {}", origin.serial);
    }
    let result = run_offer(&mut offer, prepare, &*canceled, |offer| {
        queue.flush().map_err(|err| err.to_string())?;
        queue
            .dispatch_pending(offer)
            .map(|_| ())
            .map_err(|err| err.to_string())
    });
    if trace {
        let message = format!("wayland archive drag: finished {result:?}");
        eprintln!("{message}");
    }
    source.destroy();
    let _ = queue.flush();
    complete(result);
}

fn run_offer(
    offer: &mut Offer,
    prepare: Box<dyn FnOnce() -> Result<PreparedFiles, String> + Send>,
    canceled: &dyn Fn() -> bool,
    mut dispatch_pending: impl FnMut(&mut Offer) -> Result<(), String>,
) -> Result<bool, String> {
    let started = Instant::now();
    let mut prepare = Some(prepare);
    let mut staged = None;
    let mut payload = None;
    let mut delivered = false;
    while !canceled() {
        dispatch_pending(offer)?;
        if let Some(result) = offer.finished {
            return Ok(result && delivered);
        }
        if started.elapsed() > TRANSFER_LIMIT {
            return Err("File transfer did not finish in the compositor".into());
        }
        // A physical release alone does not establish that the receiver
        // accepted the file format and the Copy operation.
        if offer.released && offer.accepts_uri && offer.copy_action && !offer.requests.is_empty() {
            if let Some(prepare) = prepare.take() {
                staged = Some(prepare());
                // Extraction can take long enough for the compositor to cancel.
                // Dispatch again while the staged files still clean up on drop.
                continue;
            }
            if let Some(files) = staged.take() {
                let files = files?;
                let mut uris = String::new();
                for path in &files.paths {
                    uris.push_str(&crate::file_uri(path)?);
                    uris.push_str("\r\n");
                }
                if canceled() {
                    return Ok(false);
                }
                (files.hand_off)()?;
                payload = Some(uris);
            }
            if let Some(uris) = &payload {
                for fd in std::mem::take(&mut offer.requests) {
                    match write_payload(fd, uris.as_bytes()) {
                        Ok(()) => delivered = true,
                        Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => {}
                        Err(error) => return Err(error.to_string()),
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(12));
    }
    Ok(false)
}

fn write_payload(fd: OwnedFd, bytes: &[u8]) -> std::io::Result<()> {
    let mut pipe = Async::new(File::from(fd))?;
    future::block_on(future::race(pipe.write_all(bytes), async {
        Timer::after(PIPE_LIMIT).await;
        Err(std::io::ErrorKind::TimedOut.into())
    }))
}

struct Offer {
    source: wl_data_source::WlDataSource,
    released: bool,
    accepts_uri: bool,
    copy_action: bool,
    requests: Vec<OwnedFd>,
    finished: Option<bool>,
}

impl Offer {
    fn new(source: wl_data_source::WlDataSource) -> Self {
        Self {
            source,
            released: false,
            accepts_uri: false,
            copy_action: false,
            requests: Vec::new(),
            finished: None,
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Offer {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Offer: ignore wl_data_device_manager::WlDataDeviceManager);

impl Dispatch<wl_data_source::WlDataSource, ()> for Offer {
    fn event(
        state: &mut Self,
        source: &wl_data_source::WlDataSource,
        event: wl_data_source::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if source != &state.source || state.finished.is_some() {
            return;
        }
        match event {
            wl_data_source::Event::Target { mime_type } => {
                state.accepts_uri = mime_type.as_deref() == Some(URI_LIST);
            }
            wl_data_source::Event::Action { dnd_action } => {
                state.copy_action =
                    dnd_action == WEnum::Value(wl_data_device_manager::DndAction::Copy);
            }
            wl_data_source::Event::DndDropPerformed => state.released = true,
            wl_data_source::Event::Send { mime_type, fd }
                if mime_type == URI_LIST && state.requests.len() < 4 =>
            {
                state.requests.push(fd)
            }
            wl_data_source::Event::DndFinished => state.finished = Some(true),
            wl_data_source::Event::Cancelled => state.finished = Some(false),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use wayland_client::Proxy;

    use super::*;

    #[test]
    fn a_compositor_cancel_during_preparation_keeps_the_result_private() {
        let (display_pipe, _server) = UnixStream::pair().unwrap();
        let connection = Connection::from_socket(display_pipe).unwrap();
        let source = wl_data_source::WlDataSource::inert(connection.backend().downgrade());
        let mut offer = Offer::new(source.clone());
        let (writer, _reader) = UnixStream::pair().unwrap();
        offer.released = true;
        offer.accepts_uri = true;
        offer.copy_action = true;
        offer.requests.push(writer.into());

        let prepared = Arc::new(AtomicBool::new(false));
        let preparing = Arc::clone(&prepared);
        let queue = connection.new_event_queue();
        let result = run_offer(
            &mut offer,
            Box::new(move || {
                preparing.store(true, Ordering::Relaxed);
                Ok(PreparedFiles {
                    paths: vec![PathBuf::from("/private/Extracted")],
                    hand_off: Box::new(|| panic!("a canceled offer retained the staged files")),
                })
            }),
            &|| false,
            |state| {
                if prepared.load(Ordering::Relaxed) {
                    Offer::event(
                        state,
                        &source,
                        wl_data_source::Event::Cancelled,
                        &(),
                        &connection,
                        &queue.handle(),
                    );
                }
                Ok(())
            },
        );
        assert_eq!(result, Ok(false));
        assert!(prepared.load(Ordering::Relaxed));
    }
}
